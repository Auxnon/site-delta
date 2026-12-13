//! petrichor64.app's web projects: `/new` makes one, `/edit?p=<id>` edits it,
//! `/play?p=<id>` plays it.
//!
//! Each project is a folder under `petrichor-projects/`, named by a number the
//! server drew (never by anything a request says), holding `meta.json` and the
//! app itself in `app/` (`scripts/`, `assets/`, `sounds/`, `icon.png`), as the
//! engine lays an app out. A new one starts as a copy of `petrichor-new-app/`,
//! made by the engine's own `chor new petrichor-new-app`.
//!
//! Ids are sqids. A sqid is an encoding, not a secret: anyone can decode one.
//! So a project has two random numbers. The play id alone (`/play?p=`) only
//! reads; the edit id goes with it in the edit link (`/edit?p=`, both numbers),
//! and only that link writes. Sharing a play link never hands out the edit
//! one. Anyone holding the edit link can edit: there are no accounts.
//!
//! A path a request names is checked before it touches the disk
//! (`app_path`): one known folder and one plain file name with an extension
//! that folder takes, nothing else. Writes go through a temporary file and a
//! rename, refuse symlinks, and are held to the size limits below.

use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use sqids::Sqids;
use std::collections::HashMap;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where projects live, and the app every new one starts as.
const ROOT: &str = "petrichor-projects";
const TEMPLATE: &str = "petrichor-new-app";

/// One file, and one project, at most.
const MAX_FILE: usize = 4 * 1024 * 1024;
const MAX_SCRIPT: usize = 512 * 1024;
const MAX_PROJECT: u64 = 32 * 1024 * 1024;
const MAX_FILES: usize = 256;
/// The engine's texture atlas is 2048 square: a bigger image can't load.
const MAX_IMAGE_SIDE: u32 = 2048;
/// New projects one address (an IPv6 /64) may make in an hour.
const NEW_PER_HOUR: usize = 20;
/// New projects everyone together may make in an hour: rotating addresses
/// (an IPv6 /64 is billions) mustn't let one person fill the disk.
const ALL_NEW_PER_HOUR: usize = 200;

/// The folders of an app and the files each takes.
const FOLDERS: &[(&str, &[&str])] = &[
    ("scripts", &["lua"]),
    ("assets", &["png", "glb", "chunk"]),
    ("sounds", &["ogg"]),
];

pub struct Projects {
    root: PathBuf,
    template: PathBuf,
    sqids: Sqids,
    /// One write at a time, so the size checks can't race each other.
    writing: tokio::sync::Mutex<()>,
    /// When each address last made projects, for `NEW_PER_HOUR`.
    made: std::sync::Mutex<HashMap<IpAddr, Vec<Instant>>>,
}

#[derive(Serialize, Deserialize)]
struct Meta {
    edit: u64,
    name: String,
    created: u64,
}

#[derive(Deserialize, Default)]
struct NewBody {
    #[serde(default)]
    name: String,
}

#[derive(Serialize)]
struct Made {
    play: String,
    edit: String,
    name: String,
}

#[derive(Serialize)]
struct Listing {
    play: String,
    name: String,
    files: Vec<FileInfo>,
}

#[derive(Serialize)]
struct FileInfo {
    path: String,
    size: u64,
}

type Shared = Arc<Projects>;

pub fn router() -> Router {
    let projects = Arc::new(Projects {
        root: PathBuf::from(ROOT),
        template: PathBuf::from(TEMPLATE),
        sqids: Sqids::builder()
            .min_length(10)
            .build()
            .expect("sqids settings"),
        writing: tokio::sync::Mutex::new(()),
        made: std::sync::Mutex::new(HashMap::new()),
    });
    let _ = std::fs::create_dir_all(&projects.root);
    Router::new()
        .route("/new", post(make))
        .route("/play/:id/cart", get(play_cart))
        .route("/edit/:id", get(listing))
        .route("/edit/:id/cart", get(edit_cart))
        .route(
            "/edit/:id/file/*path",
            get(read_file).put(write_file).delete(remove_file),
        )
        .layer(DefaultBodyLimit::max(MAX_FILE + 1024))
        .with_state(projects)
}

fn refuse(code: StatusCode, why: &str) -> Response {
    (code, no_store(), why.to_string()).into_response()
}

fn no_store() -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h
}

impl Projects {
    fn folder(&self, play: u64) -> PathBuf {
        self.root.join(play.to_string())
    }

    /// The numbers in a sqid, if it is the one canonical spelling of them:
    /// sqids decodes some other strings to the same numbers too.
    fn decode(&self, id: &str) -> Option<Vec<u64>> {
        if id.is_empty() || id.len() > 40 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let nums = self.sqids.decode(id);
        if nums.is_empty() || self.sqids.encode(&nums).ok()? != id {
            return None;
        }
        Some(nums)
    }

    fn meta(&self, play: u64) -> Option<Meta> {
        let text = std::fs::read_to_string(self.folder(play).join("meta.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The project a play link names.
    fn play(&self, id: &str) -> Option<u64> {
        match self.decode(id)?.as_slice() {
            [play] if self.meta(*play).is_some() => Some(*play),
            _ => None,
        }
    }

    /// The project an edit link names, if its edit number is right.
    fn edit(&self, id: &str) -> Option<(u64, Meta)> {
        match self.decode(id)?.as_slice() {
            [play, edit] => {
                let meta = self.meta(*play)?;
                (meta.edit == *edit).then_some((*play, meta))
            }
            _ => None,
        }
    }

    /// Room for one more project from `ip`, and for one more at all.
    fn may_make(&self, ip: IpAddr) -> bool {
        let Ok(mut made) = self.made.lock() else {
            return false;
        };
        let hour = Duration::from_secs(3600);
        made.retain(|_, v| {
            v.retain(|t| t.elapsed() < hour);
            !v.is_empty()
        });
        if made.values().map(Vec::len).sum::<usize>() >= ALL_NEW_PER_HOUR {
            return false;
        }
        let v = made.entry(rate_key(ip)).or_default();
        if v.len() >= NEW_PER_HOUR {
            return false;
        }
        v.push(Instant::now());
        true
    }
}

/// Who a rate limit counts: an IPv4 address, or an IPv6 address's /64,
/// which one person usually holds whole. A v4 address mapped into v6 is the
/// v4 address.
fn rate_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
        v4 => v4,
    }
}

/// A path inside an app, as a request names it (`scripts/main.lua`,
/// `assets/rock.png`, `icon.png`), checked: one known folder and one plain
/// name, with an extension that folder takes. Returns it relative to `app/`.
/// Nothing else reaches the disk: no `..`, no absolute paths, no
/// backslashes, no dot files, no subfolders, no other extensions.
pub fn app_path(path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split('/').collect();
    let (folder, name) = match parts.as_slice() {
        ["icon.png"] => return Some(PathBuf::from("icon.png")),
        [folder, name] => (*folder, *name),
        _ => return None,
    };
    let exts = FOLDERS.iter().find(|(f, _)| *f == folder)?.1;
    let ok_name = !name.is_empty()
        && name.len() <= 64
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
    if !ok_name || name.contains("..") {
        return None;
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    if !exts.contains(&ext.as_str()) {
        return None;
    }
    Some(PathBuf::from(folder).join(name))
}

/// The bytes are what the extension says, so a file can't pass for another
/// kind: a png really is a png of a size the engine can load, a script is
/// text, and so on.
fn content_ok(rel: &std::path::Path, bytes: &[u8]) -> Result<(), &'static str> {
    let ext = rel
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "lua" => {
            if bytes.len() > MAX_SCRIPT {
                return Err("script too big");
            }
            if std::str::from_utf8(bytes).is_err() {
                return Err("a script must be utf-8 text");
            }
        }
        "png" => {
            const SIG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            if bytes.len() < 24 || &bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
                return Err("not a png");
            }
            let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
            let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
            if w == 0 || h == 0 || w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
                return Err("image too big for the engine (2048 at most each way)");
            }
        }
        "glb" => {
            if bytes.len() < 12 || &bytes[..4] != b"glTF" {
                return Err("not a glb");
            }
        }
        "chunk" => {
            if bytes.len() < 5 || &bytes[..4] != b"P64C" {
                return Err("not a chunk");
            }
        }
        "ogg" => {
            if bytes.len() < 4 || &bytes[..4] != b"OggS" {
                return Err("not an ogg");
            }
        }
        _ => return Err("not a file an app takes"),
    }
    Ok(())
}

/// Every file of an app that `app_path` would accept, relative to `app/`,
/// with its size. Symlinks and anything else are skipped.
fn app_files(app: &std::path::Path) -> Vec<(PathBuf, u64)> {
    let mut out = vec![];
    let regular = |p: &std::path::Path| {
        std::fs::symlink_metadata(p)
            .ok()
            .filter(|m| m.file_type().is_file())
            .map(|m| m.len())
    };
    if let Some(n) = regular(&app.join("icon.png")) {
        out.push((PathBuf::from("icon.png"), n));
    }
    for (folder, _) in FOLDERS {
        let Ok(dir) = std::fs::read_dir(app.join(folder)) else {
            continue;
        };
        let mut names: Vec<String> = dir
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for name in names {
            let Some(rel) = app_path(&format!("{folder}/{name}")) else {
                continue;
            };
            if let Some(n) = regular(&app.join(&rel)) {
                out.push((rel, n));
            }
        }
    }
    out
}

/// The app as a zip the engine loads like a `.game.png`. Stored, not
/// deflated: the engine reads only stored entries (its own packer writes
/// them so), and pngs, oggs and glbs are compressed already.
fn cart(app: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    for (rel, _) in app_files(app) {
        let bytes = std::fs::read(app.join(&rel))?;
        let name = format!("app/{}", rel.to_string_lossy());
        zip.start_file(name, opts).map_err(std::io::Error::other)?;
        zip.write_all(&bytes)?;
    }
    Ok(zip.finish().map_err(std::io::Error::other)?.into_inner())
}

fn cart_response(app: &std::path::Path) -> Response {
    match cart(app) {
        Ok(bytes) => {
            let mut h = no_store();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
            (h, bytes).into_response()
        }
        Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "couldn't pack the app"),
    }
}

/// A plain project name, or "app".
fn clean_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == ' ')
        .take(40)
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "app".into()
    } else {
        s
    }
}

fn copy_template(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for (folder, _) in FOLDERS {
        std::fs::create_dir_all(to.join(folder))?;
    }
    for (rel, _) in app_files(from) {
        std::fs::copy(from.join(&rel), to.join(&rel))?;
    }
    Ok(())
}

async fn make(
    State(p): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Option<Json<NewBody>>,
) -> Response {
    // Only a JSON post: a page on another site can send a form or plain
    // text here without the browser asking first, but not JSON, so this
    // keeps other sites from making apps from their visitors' addresses.
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "send json");
    }
    if !p.may_make(addr.ip()) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many new apps for now, try later");
    }
    let name = clean_name(&body.map(|b| b.0).unwrap_or_default().name);
    // a fresh folder: draw again on the (unlikely) chance the number is taken
    let mut play = 0;
    for _ in 0..8 {
        let n: u64 = rand::random();
        if n != 0 && std::fs::create_dir(p.folder(n)).is_ok() {
            play = n;
            break;
        }
    }
    if play == 0 {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, "couldn't make a folder");
    }
    let edit: u64 = rand::random();
    let folder = p.folder(play);
    let meta = Meta {
        edit,
        name: name.clone(),
        created: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    };
    let ok = copy_template(&p.template, &folder.join("app")).is_ok()
        && serde_json::to_string(&meta)
            .ok()
            .is_some_and(|m| std::fs::write(folder.join("meta.json"), m).is_ok());
    let ids = (p.sqids.encode(&[play]), p.sqids.encode(&[play, edit]));
    match (ok, ids) {
        (true, (Ok(play), Ok(edit))) => {
            (no_store(), Json(Made { play, edit, name })).into_response()
        }
        _ => {
            let _ = std::fs::remove_dir_all(&folder);
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "couldn't make the app")
        }
    }
}

async fn play_cart(State(p): State<Shared>, Path(id): Path<String>) -> Response {
    match p.play(&id) {
        Some(play) => cart_response(&p.folder(play).join("app")),
        None => refuse(StatusCode::NOT_FOUND, "no such app"),
    }
}

async fn edit_cart(State(p): State<Shared>, Path(id): Path<String>) -> Response {
    match p.edit(&id) {
        Some((play, _)) => cart_response(&p.folder(play).join("app")),
        None => refuse(StatusCode::NOT_FOUND, "no such app"),
    }
}

async fn listing(State(p): State<Shared>, Path(id): Path<String>) -> Response {
    let Some((play, meta)) = p.edit(&id) else {
        return refuse(StatusCode::NOT_FOUND, "no such app");
    };
    let files = app_files(&p.folder(play).join("app"))
        .into_iter()
        .map(|(rel, size)| FileInfo {
            path: rel.to_string_lossy().into_owned(),
            size,
        })
        .collect();
    let play = p.sqids.encode(&[play]).unwrap_or_default();
    (
        no_store(),
        Json(Listing {
            play,
            name: meta.name,
            files,
        }),
    )
        .into_response()
}

async fn read_file(State(p): State<Shared>, Path((id, path)): Path<(String, String)>) -> Response {
    let (Some((play, _)), Some(rel)) = (p.edit(&id), app_path(&path)) else {
        return refuse(StatusCode::NOT_FOUND, "no such file");
    };
    let full = p.folder(play).join("app").join(&rel);
    let is_file = std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_file());
    match (is_file, std::fs::read(&full)) {
        (true, Ok(bytes)) => {
            // Never something a browser would render or run on this site.
            let mut h = no_store();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
            h.insert(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("sandbox; default-src 'none'"),
            );
            (h, bytes).into_response()
        }
        _ => refuse(StatusCode::NOT_FOUND, "no such file"),
    }
}

async fn write_file(
    State(p): State<Shared>,
    Path((id, path)): Path<(String, String)>,
    bytes: Bytes,
) -> Response {
    let Some((play, _)) = p.edit(&id) else {
        return refuse(StatusCode::NOT_FOUND, "no such app");
    };
    let Some(rel) = app_path(&path) else {
        return refuse(StatusCode::BAD_REQUEST, "not a file an app takes");
    };
    if bytes.len() > MAX_FILE {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, "file too big");
    }
    if let Err(why) = content_ok(&rel, &bytes) {
        return refuse(StatusCode::BAD_REQUEST, why);
    }
    let _one = p.writing.lock().await;
    let app = p.folder(play).join("app");
    let full = app.join(&rel);
    let existing = std::fs::symlink_metadata(&full).ok();
    if existing.as_ref().is_some_and(|m| !m.file_type().is_file()) {
        return refuse(StatusCode::CONFLICT, "something else is there");
    }
    let files = app_files(&app);
    let others: u64 = files.iter().filter(|(r, _)| *r != rel).map(|(_, n)| n).sum();
    if others + bytes.len() as u64 > MAX_PROJECT {
        return refuse(StatusCode::INSUFFICIENT_STORAGE, "the app is full (32 MB)");
    }
    if existing.is_none() && files.len() >= MAX_FILES {
        return refuse(StatusCode::INSUFFICIENT_STORAGE, "the app has too many files");
    }
    let Some(folder) = full.parent() else {
        return refuse(StatusCode::BAD_REQUEST, "bad path");
    };
    if std::fs::symlink_metadata(folder).is_ok_and(|m| !m.file_type().is_dir())
        || std::fs::create_dir_all(folder).is_err()
    {
        return refuse(StatusCode::CONFLICT, "something else is there");
    }
    // whole or not at all: a crash mid-write leaves the old file
    let tmp = folder.join(format!(".write-{}", rand::random::<u64>()));
    let done = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &full));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, "couldn't write it");
    }
    (StatusCode::NO_CONTENT, no_store()).into_response()
}

async fn remove_file(
    State(p): State<Shared>,
    Path((id, path)): Path<(String, String)>,
) -> Response {
    let (Some((play, _)), Some(rel)) = (p.edit(&id), app_path(&path)) else {
        return refuse(StatusCode::NOT_FOUND, "no such file");
    };
    let _one = p.writing.lock().await;
    let full = p.folder(play).join("app").join(rel);
    let is_file = std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_file());
    if is_file && std::fs::remove_file(&full).is_ok() {
        (StatusCode::NO_CONTENT, no_store()).into_response()
    } else {
        refuse(StatusCode::NOT_FOUND, "no such file")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_app_files_pass() {
        assert_eq!(app_path("scripts/main.lua"), Some(PathBuf::from("scripts/main.lua")));
        assert_eq!(app_path("assets/rock.png"), Some(PathBuf::from("assets/rock.png")));
        assert_eq!(app_path("icon.png"), Some(PathBuf::from("icon.png")));
        for bad in [
            "../meta.json",
            "scripts/../../x.lua",
            "/etc/passwd",
            "scripts/a/b.lua",
            "scripts/.hidden.lua",
            "scripts/..lua",
            "scripts\\main.lua",
            "assets/page.html",
            "assets/x.svg",
            "scripts/main.png",
            "meta.json",
            "other/x.png",
            "scripts/",
            "",
            "scripts/ma in.lua",
            "scripts/main.lua\0.png",
            "scripts/%2e%2e.lua",
        ] {
            assert_eq!(app_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn content_must_match_its_kind() {
        let lua = PathBuf::from("scripts/a.lua");
        assert!(content_ok(&lua, b"print(1)").is_ok());
        assert!(content_ok(&lua, &[0xff, 0xfe]).is_err());
        let png = PathBuf::from("assets/a.png");
        assert!(content_ok(&png, b"<html><script>").is_err());
        let mut head = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        head.extend_from_slice(b"IHDR");
        let mut ok = head.clone();
        ok.extend_from_slice(&16u32.to_be_bytes());
        ok.extend_from_slice(&16u32.to_be_bytes());
        assert!(content_ok(&png, &ok).is_ok());
        let mut huge = head;
        huge.extend_from_slice(&100_000u32.to_be_bytes());
        huge.extend_from_slice(&16u32.to_be_bytes());
        assert!(content_ok(&png, &huge).is_err(), "a decompression bomb's header");
    }

    #[test]
    fn rate_limits_count_a_v6_64_as_one() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
        let c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(rate_key(a), rate_key(b));
        assert_ne!(rate_key(a), rate_key(c));
        let v4: IpAddr = "203.0.113.7".parse().unwrap();
        let mapped: IpAddr = "::ffff:203.0.113.7".parse().unwrap();
        assert_eq!(rate_key(mapped), v4);
        assert_eq!(rate_key(v4), v4);
    }

    #[test]
    fn a_sqid_has_one_spelling() {
        let s = Sqids::builder().min_length(10).build().unwrap();
        let p = Projects {
            root: PathBuf::new(),
            template: PathBuf::new(),
            sqids: s,
            writing: tokio::sync::Mutex::new(()),
            made: std::sync::Mutex::new(HashMap::new()),
        };
        let id = p.sqids.encode(&[12345, 678]).unwrap();
        assert_eq!(p.decode(&id), Some(vec![12345, 678]));
        assert_eq!(p.decode("../../etc"), None);
        assert_eq!(p.decode(""), None);
    }
}
