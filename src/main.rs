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
                        }
                        Err(e) => { eprintln!("compare error: {}", e); std::process::exit(1); }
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
