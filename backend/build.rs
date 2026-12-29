use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn extract_recent_releases(md: &str, max_sections: usize) -> String {
    let mut out = Vec::new();
    let mut sections = 0usize;
    let mut started = false;

    for line in md.lines() {
        let t = line.trim_start();
        let is_release_heading = (t.starts_with("## v") || t.starts_with("### v"))
            && t.chars()
                .skip_while(|c| *c == '#' || *c == ' ')
                .nth(1)
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);

        if is_release_heading {
            if sections >= max_sections {
                break;
            }
            sections += 1;
            started = true;
        }
        if started {
            out.push(line);
        }
    }

    if out.is_empty() {
        String::new()
    } else {
        out.join("\n") + "\n"
    }
}

fn find_development_md() -> Option<PathBuf> {
    for cand in ["./DEVELOPMENT.md", "../DEVELOPMENT.md"] {
        let p = Path::new(cand);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=XKEEN_ROUTE_VERSION");
    println!("cargo:rerun-if-env-changed=XKEEN_FLEET_PUBKEYS");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR must be set");
    let dest = Path::new(&out_dir).join("embedded_changelog.md");

    let content = if let Some(dev_md) = find_development_md() {
        println!("cargo:rerun-if-changed={}", dev_md.display());
        let raw = fs::read_to_string(&dev_md).unwrap_or_default();
        extract_recent_releases(&raw, 3)
    } else {
        println!("cargo:rerun-if-changed=./DEVELOPMENT.md");
        println!("cargo:rerun-if-changed=../DEVELOPMENT.md");
        println!("cargo:warning=DEVELOPMENT.md not found; embedded_changelog.md will be empty");
        String::new()
    };

    fs::write(&dest, content).expect("failed to write embedded_changelog.md");
}
