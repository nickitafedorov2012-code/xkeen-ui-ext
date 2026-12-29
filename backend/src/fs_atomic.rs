//! Атомарные файловые операции ядра (tmp + fsync + rename + fsync родительского каталога).
//! Вынесено из `crate::api` в core-слой для устранения инверсии зависимостей `core -> api` (BUG-230).

pub fn sync_parent_dir(path: &std::path::Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        let dir_path = if parent.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            parent
        };
        if let Ok(dir) = std::fs::File::open(dir_path) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(unix)]
fn is_secret_bearing_path(path: &std::path::Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "config.json"
        || name.starts_with("config.json.")
        || name == "AdGuardHome.yaml"
        || name == "revoked_tokens.json"
        || name.ends_with(".bak")
}

/// Атомарная запись файла на диск (tmp + rename + fsync родительского каталога).
pub async fn atomic_write_file(
    path: impl AsRef<std::path::Path>,
    content: &str,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let p = path.as_ref();
    if let Some(parent) = p.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = format!("{}.{}.{}.tmp", p.display(), std::process::id(), nonce);
    #[cfg(unix)]
    let secret = is_secret_bearing_path(p);

    let write_res: Result<(), String> = async {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if secret {
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp)
            .await
            .map_err(|e| format!("Ошибка записи {tmp}: {e}"))?;
        f.write_all(content.as_bytes())
            .await
            .map_err(|e| format!("Ошибка записи {tmp}: {e}"))?;
        f.flush()
            .await
            .map_err(|e| format!("Ошибка записи {tmp}: {e}"))?;
        f.sync_all()
            .await
            .map_err(|e| format!("Ошибка fsync {tmp}: {e}"))?;
        #[cfg(unix)]
        if secret {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
        }
        Ok(())
    }
    .await;

    if let Err(e) = write_res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    if let Err(e) = tokio::fs::rename(&tmp, p).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(format!("Ошибка атомарного сохранения {}: {e}", p.display()));
    }
    let p_owned = p.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || sync_parent_dir(&p_owned)).await;
    Ok(())
}
