mod compare;
mod filter;
mod index;
mod model;
mod progress;
mod server;
mod state;
mod sync;
mod timeutil;
mod usb;
mod zipfs;

use std::path::PathBuf;

fn usage() {
    println!("sync_zip_rust - sync a folder with a zip archive on a removable drive");
    println!("Usage:");
    println!("  sync_zip_rust [--port 8900] [--no-open]                 start the web UI");
    println!("  sync_zip_rust --compare <left_dir> <right_zip> [--json] compare only");
    println!("  sync_zip_rust --sync    <left_dir> <right_zip> [--variant two_way|mirror|update] [--versioning]");
    println!("  sync_zip_rust --drives                                  list drives");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "--help" | "-h" => { usage(); return; }
            "--drives" => {
                println!("{}", serde_json::to_string_pretty(&usb::list_drives()).unwrap_or_default());
                return;
            }
            "--batch" => {
                if args.len() < 3 { usage(); std::process::exit(2); }
                let batch_file = PathBuf::from(args[2].trim().trim_matches('"'));
                let mut log_path: Option<String> = None;
                let mut k = 3;
                while k < args.len() {
                    match args[k].as_str() {
                        "--log" if k + 1 < args.len() => { log_path = Some(args[k + 1].clone()); k += 2; }
                        _ => k += 1,
                    }
                }
                let txt = match std::fs::read_to_string(&batch_file) {
                    Ok(t) => t,
                    Err(e) => { eprintln!("batch: cannot read {:?}: {}", batch_file, e); std::process::exit(2); }
                };
                let cfg: serde_json::Value = match serde_json::from_str(&txt) {
                    Ok(v) => v,
                    Err(e) => { eprintln!("batch: bad json: {}", e); std::process::exit(2); }
                };
                // .szr.json style {pairs:[{left,right,...}]} or .szr_batch {pairs or pair}
                let pairs: Vec<serde_json::Value> = cfg.get("pairs").and_then(|v| v.as_array()).cloned()
                    .or_else(|| cfg.get("pair").map(|v| vec![v.clone()]))
                    .unwrap_or_default();
                if pairs.is_empty() { eprintln!("batch: no pairs"); std::process::exit(2); }
                let mut out_lines: Vec<String> = Vec::new();
                let mut rc = 0;
                for pv in pairs {
                    let l = pv.get("left").and_then(|v| v.as_str()).unwrap_or("");
                    let r = pv.get("right").and_then(|v| v.as_str()).unwrap_or("");
                    if l.is_empty() || r.is_empty() { rc = 2; out_lines.push("pair: missing left/right".into()); continue; }
                    let mut st = model::PairSettings::default();
                    if let Some(v) = pv.get("sync_variant").and_then(|v| v.as_str()) {
                        st.sync_variant = match v { "mirror" => model::SyncVariant::Mirror, "update" => model::SyncVariant::Update, "custom" => model::SyncVariant::Custom, _ => model::SyncVariant::TwoWay };
                    }
                    if let Some(v) = pv.get("compare_variant").and_then(|v| v.as_str()) {
                        st.compare_variant = match v { "content" => model::CompareVariant::Content, "size" => model::CompareVariant::Size, _ => model::CompareVariant::TimeSize };
                    }
                    if let Some(v) = pv.get("versioning").and_then(|v| v.as_bool()) { st.versioning = v; }
                    if let Some(f) = pv.get("filters") {
                        let parse_list = |v: &serde_json::Value| -> Vec<String> {
                            match v {
                                serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
                                serde_json::Value::String(x) => x.split(|c| c == '|' || c == '\n' || c == '\r')
                                    .map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect(),
                                _ => Vec::new(),
                            }
                        };
                        if let Some(x) = f.get("include") { st.filter.include = parse_list(x); }
                        if let Some(x) = f.get("exclude") { st.filter.exclude = parse_list(x); }
                    }
                    let left = PathBuf::from(l);
                    let right = sync::normalize_zip_path(std::path::Path::new(r));
                    match sync::run_sync(&left, &right, &st) {
                        Ok(su) => out_lines.push(format!("{}", serde_json::to_string(&su).unwrap_or_default())),
                        Err(e) => { rc = 2; out_lines.push(format!("sync error: {}", e)); }
                    }
                }
                let log_txt = format!("{}\n", out_lines.join("\n"));
                if let Some(lp) = log_path { let _ = std::fs::write(&lp, &log_txt); }
                println!("{}", out_lines.join("\n"));
                std::process::exit(rc);
            }
            "--compare" | "--sync" => {
                let mode = args[1].clone();
                if args.len() < 4 { usage(); std::process::exit(2); }
                let left = PathBuf::from(args[2].trim().trim_matches('"'));
                let right = sync::normalize_zip_path(std::path::Path::new(&args[3]));
                let mut settings = model::PairSettings::default();
                let mut json = false;
                let mut i = 4;
                while i < args.len() {
                    match args[i].as_str() {
                        "--variant" if i + 1 < args.len() => {
                            settings.sync_variant = match args[i + 1].as_str() {
                                "mirror" => model::SyncVariant::Mirror,
                                "update" => model::SyncVariant::Update,
                                "custom" => model::SyncVariant::Custom,
                                _ => model::SyncVariant::TwoWay,
                            };
                            i += 2;
                        }
                        "--compare-variant" if i + 1 < args.len() => {
                            settings.compare_variant = match args[i + 1].as_str() {
                                "content" => model::CompareVariant::Content,
                                "size" => model::CompareVariant::Size,
                                _ => model::CompareVariant::TimeSize,
                            };
                            i += 2;
                        }
                        "--versioning" => { settings.versioning = true; i += 1; }
                        "--json" => { json = true; i += 1; }
                        _ => { i += 1; }
                    }
                }
                if mode == "--compare" {
                    match compare::compare(&left, &right, &settings) {
                        Ok(r) => {
                            if json { println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default()); }
                            else {
                                println!("left:  {}", r.left);
                                println!("right: {} ({} bytes)", r.right, r.zip_size);
                                println!("summary: total={} equal={} only_left={} only_right={} left_newer={} right_newer={} conflict={} moves={}",
                                    r.summary.total, r.summary.equal, r.summary.only_left, r.summary.only_right,
                                    r.summary.left_newer, r.summary.right_newer, r.summary.conflict, r.summary.moves);
                                for row in r.rows.iter().filter(|x| x.category != model::Category::Equal).take(200) {
                                    println!("  {:?}/{:?}  {}  {}", row.category, row.action, row.path, row.note);
                                }
                            }
                            // exit code per PRD §4.6.4: 0=一致, 1=有差异, 2=错误
                            let differs = r.summary.equal < r.summary.total;
                            std::process::exit(if differs { 1 } else { 0 });
                        }
                        Err(e) => { eprintln!("compare error: {}", e); std::process::exit(2); }
                    }
                } else {
                    match sync::run_sync(&left, &right, &settings) {
                        Ok(s) => println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default()),
                        Err(e) => { eprintln!("sync error: {}", e); std::process::exit(1); }
                    }
                }
                return;
            }
            _ => {}
        }
    }
    let mut port: u16 = 8900;
    let mut no_open = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" if i + 1 < args.len() => { port = args[i + 1].parse().unwrap_or(8900); i += 2; }
            "--no-open" => { no_open = true; i += 1; }
            _ => i += 1,
        }
    }
    if !no_open {
        let url = format!("http://127.0.0.1:{}", port);
        #[cfg(windows)]
        { let _ = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn(); }
    }
    server::serve(port);
}
