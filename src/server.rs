use std::fs::{self, File};
use std::io::{self, BufReader};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use tiny_http::{Header, Response, Server, StatusCode};

#[derive(Clone, Debug, Serialize)]
pub struct SharedFile {
    pub id: u64,
    pub name: String,
    pub size: u64,
    #[serde(skip)]
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub enum ServerEvent {
    Received { path: PathBuf, size: u64 },
    Downloaded { name: String },
    Error(String),
}

pub struct DropServer {
    pub url: String,
    pub ip: String,
    pub port: u16,
    pub receive_dir: PathBuf,
    shared: Arc<Mutex<Vec<SharedFile>>>,
}

impl DropServer {
    pub fn start(
        tx: Sender<ServerEvent>,
        ctx: eframe::egui::Context,
    ) -> Result<Self, String> {
        let receive_dir = default_receive_dir();
        fs::create_dir_all(&receive_dir).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;

        let server = Server::http("0.0.0.0:8787")
            .or_else(|_| Server::http("0.0.0.0:0"))
            .map_err(|e| format!("Sunucu başlatılamadı: {e}"))?;

        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .unwrap_or(8787);
        let ip = local_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        let url = format!("http://{ip}:{port}");

        let shared: Arc<Mutex<Vec<SharedFile>>> = Arc::new(Mutex::new(Vec::new()));
        let shared_thread = shared.clone();
        let recv_thread = receive_dir.clone();

        thread::spawn(move || {
            for req in server.incoming_requests() {
                let s = shared_thread.clone();
                let r = recv_thread.clone();
                let tx_c = tx.clone();
                let ctx_c = ctx.clone();
                thread::spawn(move || {
                    handle_request(req, s, r, tx_c, ctx_c);
                });
            }
        });

        Ok(Self {
            url,
            ip,
            port,
            receive_dir,
            shared,
        })
    }

    pub fn set_shared_files(&self, files: Vec<SharedFile>) {
        if let Ok(mut g) = self.shared.lock() {
            *g = files;
        }
    }
}

fn handle_request(
    mut req: tiny_http::Request,
    shared: Arc<Mutex<Vec<SharedFile>>>,
    receive_dir: PathBuf,
    tx: Sender<ServerEvent>,
    ctx: eframe::egui::Context,
) {
    let raw_url = req.url().to_string();
    let (path, query) = raw_url.split_once('?').unwrap_or((&raw_url, ""));

    match (req.method().as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => {
            let resp = Response::from_string(PHONE_HTML)
                .with_header(header("Content-Type", "text/html; charset=utf-8"));
            let _ = req.respond(resp);
        }
        ("GET", "/api/files") => {
            let json = shared
                .lock()
                .ok()
                .and_then(|g| serde_json::to_string(&*g).ok())
                .unwrap_or_else(|| "[]".to_string());
            let resp = Response::from_string(json)
                .with_header(header("Content-Type", "application/json; charset=utf-8"))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        ("GET", p) if p.starts_with("/download/") => {
            let id_str = &p["/download/".len()..];
            let Ok(id) = id_str.parse::<u64>() else {
                let _ = req.respond(Response::from_string("Bad ID").with_status_code(StatusCode(400)));
                return;
            };
            let found = shared
                .lock()
                .ok()
                .and_then(|g| g.iter().find(|f| f.id == id).cloned());
            let Some(file_info) = found else {
                let _ = req.respond(Response::from_string("Not found").with_status_code(StatusCode(404)));
                return;
            };
            match File::open(&file_info.path) {
                Ok(file) => {
                    let safe_name = file_info.name.replace('"', "_");
                    let disp = format!("attachment; filename=\"{safe_name}\"");
                    let resp = Response::from_file(file)
                        .with_header(header("Content-Type", "application/octet-stream"))
                        .with_header(header("Content-Disposition", &disp));
                    let _ = tx.send(ServerEvent::Downloaded {
                        name: file_info.name.clone(),
                    });
                    ctx.request_repaint();
                    let _ = req.respond(resp);
                }
                Err(_) => {
                    let _ = req.respond(Response::from_string("File missing").with_status_code(StatusCode(404)));
                }
            }
        }
        ("POST", "/upload") => {
            let raw_name = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("name="))
                .map(percent_decode)
                .unwrap_or_else(|| "dosya.bin".to_string());
            let clean_name = sanitize_filename(&raw_name);
            let target = unique_path(&receive_dir, &clean_name);

            let result = File::create(&target).and_then(|mut out| {
                let mut reader = BufReader::new(req.as_reader());
                io::copy(&mut reader, &mut out)
            });

            match result {
                Ok(size) => {
                    let _ = tx.send(ServerEvent::Received { path: target, size });
                    ctx.request_repaint();
                    let resp = Response::from_string("{\"ok\":true}")
                        .with_header(header("Content-Type", "application/json"));
                    let _ = req.respond(resp);
                }
                Err(e) => {
                    let _ = fs::remove_file(&target);
                    let _ = tx.send(ServerEvent::Error(format!("Yükleme hatası: {e}")));
                    ctx.request_repaint();
                    let _ = req.respond(
                        Response::from_string(format!("Upload failed: {e}"))
                            .with_status_code(StatusCode(500)),
                    );
                }
            }
        }
        _ => {
            let _ = req.respond(Response::from_string("Not found").with_status_code(StatusCode(404)));
        }
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

pub fn local_lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?;
    Some(addr.ip().to_string())
}

pub fn default_receive_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads").join("RustyDrop");
    }
    PathBuf::from("RustyDrop")
}

fn sanitize_filename(name: &str) -> String {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("dosya.bin")
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "dosya.bin".to_string()
    } else {
        cleaned
    }
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("dosya");
    let ext = p.extension().and_then(|s| s.to_str());
    for i in 2..=999 {
        let next = match ext {
            Some(e) => dir.join(format!("{stem}_{i}.{e}")),
            None => dir.join(format!("{stem}_{i}")),
        };
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}_new"))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

const PHONE_HTML: &str = r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Rusty Drop</title>
<style>
  *{box-sizing:border-box;margin:0;padding:0}
  body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;background:#12141a;color:#f3f4f6;padding:18px;max-width:560px;margin:0 auto}
  .top{display:flex;align-items:center;gap:10px;margin-bottom:18px}
  .logo{width:38px;height:38px;border-radius:10px;background:linear-gradient(135deg,#0891b2,#2dd4bf);display:flex;align-items:center;justify-content:center;font-weight:800;font-size:20px;color:#fff}
  h1{font-size:20px}
  .sub{font-size:12px;color:#9ca3af}
  .card{background:#1c1f28;border:1px solid #323746;border-radius:14px;padding:16px;margin-bottom:14px}
  .card h2{font-size:14px;color:#2dd4bf;margin-bottom:12px;letter-spacing:.3px}
  .upload-btn{display:block;width:100%;text-align:center;padding:14px;border-radius:10px;background:linear-gradient(135deg,#0891b2,#2dd4bf);color:#0b1215;font-weight:700;font-size:15px;border:none;cursor:pointer}
  input[type=file]{display:none}
  .bar-wrap{height:10px;background:#2b3040;border-radius:6px;margin-top:12px;overflow:hidden;display:none}
  .bar{height:100%;width:0%;background:#2dd4bf;transition:width .1s}
  .status{font-size:13px;color:#a5abb8;margin-top:8px;text-align:center}
  .file{display:flex;align-items:center;justify-content:space-between;gap:10px;padding:11px;background:#252936;border-radius:10px;margin-bottom:8px}
  .fname{font-size:14px;font-weight:600;word-break:break-all}
  .fsize{font-size:12px;color:#9ca3af}
  .dl{background:#2dd4bf;color:#0b1215;text-decoration:none;padding:8px 14px;border-radius:8px;font-weight:700;font-size:13px;white-space:nowrap}
  .empty{color:#9ca3af;font-size:13px;text-align:center;padding:14px 0}
</style>
</head>
<body>
  <div class="top">
    <div class="logo">⇄</div>
    <div><h1>Rusty Drop</h1><div class="sub">Yerel Wi-Fi dosya paylaşımı (Rustydex)</div></div>
  </div>

  <div class="card">
    <h2>Telefondan PC'ye Gönder</h2>
    <label class="upload-btn">
      📤 Fotoğraf / Video / Dosya Seç
      <input id="picker" type="file" multiple>
    </label>
    <div class="bar-wrap" id="barWrap"><div class="bar" id="bar"></div></div>
    <div class="status" id="status">Seçilen dosyalar doğrudan PC'ye aktarılır.</div>
  </div>

  <div class="card">
    <h2>PC'den İndir</h2>
    <div id="files"><div class="empty">Yükleniyor...</div></div>
  </div>

<script>
function fmt(b){
  if(b>=1073741824)return(b/1073741824).toFixed(2)+' GB';
  if(b>=1048576)return(b/1048576).toFixed(1)+' MB';
  if(b>=1024)return Math.round(b/1024)+' KB';
  return b+' B';
}
async function loadFiles(){
  try{
    const r = await fetch('/api/files',{cache:'no-store'});
    const list = await r.json();
    const box = document.getElementById('files');
    if(!list.length){box.innerHTML='<div class="empty">PC\'de paylaşılan dosya yok.</div>';return;}
    box.innerHTML = list.map(f =>
      `<div class="file"><div><div class="fname">${f.name.replace(/</g,'&lt;')}</div><div class="fsize">${fmt(f.size)}</div></div><a class="dl" href="/download/${f.id}">İndir</a></div>`
    ).join('');
  }catch(e){}
}
document.getElementById('picker').addEventListener('change', async (e) => {
  const files = Array.from(e.target.files || []);
  if(!files.length) return;
  const barWrap = document.getElementById('barWrap');
  const bar = document.getElementById('bar');
  const status = document.getElementById('status');
  barWrap.style.display='block';
  for(let i=0;i<files.length;i++){
    const f = files[i];
    await new Promise((resolve) => {
      const xhr = new XMLHttpRequest();
      xhr.open('POST', '/upload?name=' + encodeURIComponent(f.name), true);
      xhr.upload.onprogress = (ev) => {
        if(ev.lengthComputable){
          const pct = Math.round(ev.loaded / ev.total * 100);
          bar.style.width = pct + '%';
          status.textContent = `(${i+1}/${files.length}) ${f.name} — %${pct}`;
        }
      };
      xhr.onload = () => resolve();
      xhr.onerror = () => resolve();
      xhr.send(f);
    });
  }
  bar.style.width='100%';
  status.textContent = `✓ ${files.length} dosya PC'ye gönderildi!`;
  e.target.value='';
});
loadFiles();
setInterval(loadFiles, 2500);
</script>
</body>
</html>
"#;
