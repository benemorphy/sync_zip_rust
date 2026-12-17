//! Tiny HTTP server (std::net only) serving the embedded UI and JSON API.

use crate::compare::compare;
use crate::model::*;
use crate::state;
use crate::sync::run_sync;
use crate::usb;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const APP_CSS: &str = include_str!("../web/app.css");

static SYNC_LOCK: Mutex<()> = Mutex::new(());

pub fn serve(port: u16) {
    let addr = format!("127.0.0.1:{}", port);
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => { eprintln!("无法监听 {}: {}", addr, e); std::process::exit(1); }
    };
    println!("sync_zip_rust listening on http://{}", addr);
    for stream in listener.incoming() {
        if let Ok(s) = stream {
            std::thread::spawn(move || { let _ = handle(s); });
        }
    }
}

fn handle(mut s: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 2 { return Ok(()); }
    let method = parts[0].to_string();
    let path = parts[1].split('?').next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        if n == 0 || h == "\r\n" || h == "\n" { break; }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        use std::io::Read;
        reader.read_exact(&mut body)?;
    }

    let (status, ctype, data): (u16, &str, Vec<u8>) = match (method.as_str(), path.as_str()) {
        ("GET", "/") => (200, "text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec()),
        ("GET", "/app.js") => (200, "application/javascript; charset=utf-8", APP_JS.as_bytes().to_vec()),
        ("GET", "/app.css") => (200, "text/css; charset=utf-8", APP_CSS.as_bytes().to_vec()),
        ("GET", "/api/drives") => json_ok(&usb::list_drives()),
        ("GET", "/api/progress") => (200, "application/json; charset=utf-8", serde_json::to_vec(&crate::progress::snapshot()).unwrap_or_default()),
        ("GET", "/api/fs") => match parse_query(&line) {
            _ => match serde_json::from_slice::<serde_json::Value>(b"{}") { _ => (200, "application/json", b"{}".to_vec()) }
        },
        ("GET", "/api/state") => {
            // query: ?left=..&right=..
            let q = query_of(&line);
            let left = q.get("left").cloned().unwrap_or_default();
            let right = q.get("right").cloned().unwrap_or_default();
            if left.is_empty() || right.is_empty() { bad("缺少 left/right 参数") }
            else {
                let (lp, rp) = (PathBuf::from(&left), PathBuf::from(&right));
                match state::load(&lp, &rp) {
                    Some(st) => json_ok(&st),
                    None => (200, "application/json", b"{\"exists\":false}".to_vec()),
                }
            }
        }
        ("POST", "/api/compare") => match serde_json::from_slice::<CompareRequest>(&body) {
            Ok(req) => {
                let lp = PathBuf::from(req.left.trim().trim_matches('"'));
                let rp = crate::sync::normalize_zip_path(Path::new(&req.right));
                match compare(&lp, &rp, &req.settings) {
                    Ok(resp) => json_ok(&resp),
                    Err(e) => bad(&e),
                }
            }
            Err(e) => bad(&format!("请求解析失败: {}", e)),
        },
        ("POST", "/api/sync") => match serde_json::from_slice::<SyncRequest>(&body) {
            Ok(req) => {
                let lp = PathBuf::from(req.left.trim().trim_matches('"'));
                let rp = crate::sync::normalize_zip_path(Path::new(&req.right));
                let _g = SYNC_LOCK.lock();
                match run_sync(&lp, &rp, &req.settings) {
                    Ok(sum) => json_ok(&sum),
                    Err(e) => bad(&e),
                }
            }
            Err(e) => bad(&format!("请求解析失败: {}", e)),
        },
        ("GET", p) if p.starts_with("/api/browse") => {
            let q = query_of(&line);
            let dir = q.get("dir").cloned().unwrap_or_else(|| "C:/".into());
            match browse(&PathBuf::from(dir)) { Ok(v) => json_ok(&v), Err(e) => bad(&e) }
        }
        _ => (404, "text/plain; charset=utf-8", b"not found".to_vec()),
    };

    let head = format!("HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", status, ctype, data.len());
    s.write_all(head.as_bytes())?;
    s.write_all(&data)?;
    Ok(())
}

fn parse_query(_line: &str) -> Option<String> { None }

fn query_of(line: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let qs = line.split_whitespace().nth(1).unwrap_or("").split_once('?').map(|(_, q)| q).unwrap_or("");
    for kv in qs.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            map.insert(urldecode(k), urldecode(v));
        }
    }
    map
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(v); i += 3; continue; }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn json_ok<T: serde::Serialize>(v: &T) -> (u16, &'static str, Vec<u8>) {
    (200, "application/json; charset=utf-8", serde_json::to_vec(v).unwrap_or_else(|_| b"null".to_vec()))
}

fn bad(msg: &str) -> (u16, &'static str, Vec<u8>) {
    let v = serde_json::json!({"error": msg});
    (400, "application/json; charset=utf-8", serde_json::to_vec(&v).unwrap_or_default())
}

fn browse(dir: &Path) -> Result<serde_json::Value, String> {
    let mut items = Vec::new();
    let rd = fs::read_dir(dir).map_err(|e| format!("无法读取目录 {}: {}", dir.display(), e))?;
    for e in rd.flatten() {
        let md = match e.metadata() { Ok(m) => m, Err(_) => continue };
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') { continue; }
        items.push(serde_json::json!({
            "name": name, "is_dir": md.is_dir(), "size": md.len(),
            "path": e.path().to_string_lossy().replace('\\', "/"),
        }));
    }
    items.sort_by(|a, b| {
        let ad = a["is_dir"].as_bool().unwrap_or(false); let bd = b["is_dir"].as_bool().unwrap_or(false);
        bd.cmp(&ad).then(a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()))
    });
    items.truncate(1000);
    Ok(serde_json::json!({"dir": dir.to_string_lossy().replace('\\', "/"), "items": items}))
}
