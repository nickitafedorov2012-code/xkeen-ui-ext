use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;
use std::path::Path;

#[derive(Embed)]
#[folder = "../frontend/dist"]
pub struct Assets;

const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
const CACHE_NO_CACHE: &str = "no-cache, no-store, must-revalidate";

pub fn cache_control_for(path: &str) -> &'static str {
    if path.starts_with("assets/") || path.starts_with("/assets/") {
        CACHE_IMMUTABLE
    } else {
        CACHE_NO_CACHE
    }
}

/// Раздача встроенного SPA с fallback на index.html (роутинг на стороне клиента).
pub async fn serve(uri: Uri) -> Response {
    serve_with_disk_dir(uri, Path::new("/opt/share/xkeen-route/dist")).await
}

fn static_response(
    mime: &str,
    cache_control: &'static str,
    body: impl IntoResponse,
) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache_control),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

fn error_response(status: StatusCode, msg: &'static str) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, CACHE_NO_CACHE),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        msg,
    )
        .into_response()
}

async fn serve_with_disk_dir(uri: Uri, disk_dist: &Path) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    // 0. Защита от path traversal и некорректных путей
    if path.contains("..") || path.contains('\\') || path.contains('\0') {
        return error_response(StatusCode::BAD_REQUEST, "Invalid path");
    }

    // 1. AUDIT-021: приоритет встроенных Assets бинарника над /opt/share/xkeen-route/dist
    if let Some(content) = Assets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return static_response(mime.as_ref(), cache_control_for(path), content.data);
    }

    // 2. Если запрос был к /assets/..., но файл лежит в корне dist (или наоборот) — всё ещё до диска
    if let Some(rest) = path.strip_prefix("assets/") {
        if let Some(content) = Assets::get(rest) {
            let mime = mime_guess::from_path(rest).first_or_octet_stream();
            return static_response(mime.as_ref(), CACHE_IMMUTABLE, content.data);
        }
    } else {
        let with_assets = format!("assets/{path}");
        if let Some(content) = Assets::get(&with_assets) {
            let mime = mime_guess::from_path(&with_assets).first_or_octet_stream();
            return static_response(mime.as_ref(), CACHE_IMMUTABLE, content.data);
        }
    }

    // 3. Fallback на /opt/share/xkeen-route/dist (только если файла нет во встроенных Assets)
    let disk_dist_owned = disk_dist.to_path_buf();
    let rel_path_owned = path.to_string();
    let resolved_disk_file = tokio::task::spawn_blocking(move || -> Option<std::path::PathBuf> {
        if !disk_dist_owned.is_dir() {
            return None;
        }
        let candidate = disk_dist_owned.join(&rel_path_owned);
        let canon_candidate = candidate.canonicalize().ok()?;
        let canon_dist = disk_dist_owned.canonicalize().ok()?;
        if canon_candidate.starts_with(&canon_dist) && canon_candidate.is_file() {
            Some(canon_candidate)
        } else {
            None
        }
    })
    .await
    .ok()
    .flatten();

    if let Some(canon_candidate) = resolved_disk_file {
        if let Ok(data) = tokio::fs::read(&canon_candidate).await {
            let mime = mime_guess::from_path(&canon_candidate).first_or_octet_stream();
            return static_response(mime.as_ref(), cache_control_for(path), data);
        }
    }

    // 4. Для статических ассетов (.js, .css, .ico, .svg, .png и т.д.) отдавать 404, а не index.html!
    // Возврат text/html на запрос .js ломает ES module loader браузера и приводит к чёрному экрану.
    let is_asset = path.contains('.') && !path.ends_with(".html");
    if is_asset {
        return error_response(StatusCode::NOT_FOUND, "Asset not found");
    }

    // 5. Fallback на index.html для SPA клиентского роутинга (приоритет Assets::get)
    match Assets::get("index.html") {
        Some(content) => static_response("text/html", CACHE_NO_CACHE, content.data),
        None => {
            let disk_dist_owned = disk_dist.to_path_buf();
            let resolved_idx = tokio::task::spawn_blocking(move || -> Option<std::path::PathBuf> {
                let canon_dist = disk_dist_owned.canonicalize().ok()?;
                let canon_idx = disk_dist_owned.join("index.html").canonicalize().ok()?;
                if canon_idx.starts_with(&canon_dist) && canon_idx.is_file() {
                    Some(canon_idx)
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten();
            if let Some(idx) = resolved_idx {
                if let Ok(data) = tokio::fs::read(&idx).await {
                    return static_response("text/html", CACHE_NO_CACHE, data);
                }
            }
            error_response(
                StatusCode::NOT_FOUND,
                "Фронтенд не собран: выполните `npm run build` в frontend/",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_path_traversal_rejection() {
        let bad_uris = [
            "/../../etc/shadow",
            "/dist/../../opt/etc/xkeen-route/config.json",
            "/assets/..\\..\\windows\\win.ini",
            "/test\0null",
        ];
        for u in bad_uris {
            if let Ok(uri) = u.parse::<Uri>() {
                let res = serve(uri).await;
                assert_eq!(
                    res.status(),
                    StatusCode::BAD_REQUEST,
                    "URI {} должен быть отклонён со статусом BAD_REQUEST",
                    u
                );
            }
        }
    }

    #[tokio::test]
    async fn test_cache_control_headers() {
        // 1. Root "/" must return index.html with no-cache headers
        let root_res = serve("/".parse::<Uri>().unwrap()).await;
        assert_eq!(root_res.status(), StatusCode::OK);
        assert_eq!(
            root_res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some(CACHE_NO_CACHE)
        );

        // 2. "/index.html" must return no-cache headers
        let idx_res = serve("/index.html".parse::<Uri>().unwrap()).await;
        assert_eq!(idx_res.status(), StatusCode::OK);
        assert_eq!(
            idx_res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some(CACHE_NO_CACHE)
        );

        // 3. SPA route fallback (e.g. "/whitelist" or "/servers") must return index.html with no-cache headers
        let spa_res = serve("/whitelist".parse::<Uri>().unwrap()).await;
        assert_eq!(spa_res.status(), StatusCode::OK);
        assert_eq!(
            spa_res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some(CACHE_NO_CACHE)
        );

        // 4. Missing asset "/assets/nonexistent.js" must return 404 with no-cache headers
        let not_found_asset = serve("/assets/nonexistent-123456.js".parse::<Uri>().unwrap()).await;
        assert_eq!(not_found_asset.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            not_found_asset.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some(CACHE_NO_CACHE)
        );

        // 5. Existing static asset in Assets must return immutable cache header
        if let Some(first_asset) = Assets::iter().find(|p| p.starts_with("assets/")) {
            let asset_uri = format!("/{}", first_asset).parse::<Uri>().unwrap();
            let asset_res = serve(asset_uri).await;
            assert_eq!(asset_res.status(), StatusCode::OK);
            assert_eq!(
                asset_res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
                Some(CACHE_IMMUTABLE)
            );
        }
    }

    #[tokio::test]
    async fn embedded_assets_take_priority_over_stale_disk_files() {
        use axum::body::to_bytes;

        let dir = std::env::temp_dir().join(format!(
            "xr-fe-priority-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // Подкладываем устаревший файл на диск с тем же именем, что и встроенный assets/<name>
        if let Some(first_asset) = Assets::iter().find(|p| p.starts_with("assets/")) {
            let bare_name = first_asset.strip_prefix("assets/").unwrap();
            let stale_path = dir.join(bare_name);
            std::fs::write(&stale_path, b"STALE_DISK_FILE").unwrap();

            let uri = format!("/{bare_name}").parse::<Uri>().unwrap();
            let res = serve_with_disk_dir(uri, &dir).await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = to_bytes(res.into_body(), 4 * 1024 * 1024).await.unwrap();
            assert_ne!(
                body.as_ref(),
                b"STALE_DISK_FILE",
                "embedded Assets::get(\"assets/<path>\") must take priority over disk fallback"
            );
        }

        // Файл, которого нет в Assets, должен отдаваться с диска как fallback
        std::fs::write(dir.join("disk-only-extra.txt"), b"DISK_FALLBACK_OK").unwrap();
        let disk_res = serve_with_disk_dir("/disk-only-extra.txt".parse::<Uri>().unwrap(), &dir).await;
        assert_eq!(disk_res.status(), StatusCode::OK);
        let disk_body = to_bytes(disk_res.into_body(), 1024).await.unwrap();
        assert_eq!(disk_body.as_ref(), b"DISK_FALLBACK_OK");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_bug_218_serve_frontend_nosniff_all_branches() {
        let check_nosniff = |res: &Response, label: &str| {
            assert_eq!(
                res.headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff"),
                "BUG-218: missing X-Content-Type-Options: nosniff on branch '{label}'"
            );
        };

        // Branch 0: bad path
        let bad = serve("/../etc/passwd".parse::<Uri>().unwrap()).await;
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        check_nosniff(&bad, "bad_request");

        // Branch 1: direct embedded asset
        let root = serve("/".parse::<Uri>().unwrap()).await;
        assert_eq!(root.status(), StatusCode::OK);
        check_nosniff(&root, "root");

        // Branch 2a: /assets/<root_file> fallback (strip_prefix("assets/"))
        let stripped = serve("/assets/index.html".parse::<Uri>().unwrap()).await;
        assert_eq!(stripped.status(), StatusCode::OK);
        check_nosniff(&stripped, "assets_strip_prefix_fallback");

        // Branch 2b: /<bare_asset_name> fallback (format!("assets/{path}"))
        if let Some(first_asset) = Assets::iter().find(|p| p.starts_with("assets/")) {
            let bare_name = first_asset.strip_prefix("assets/").unwrap();
            let bare_res = serve(format!("/{bare_name}").parse::<Uri>().unwrap()).await;
            assert_eq!(bare_res.status(), StatusCode::OK);
            check_nosniff(&bare_res, "assets_prefix_fallback");
        }

        // Branch 4: missing static asset 404
        let missing = serve("/assets/definitely-missing-bug218.js".parse::<Uri>().unwrap()).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        check_nosniff(&missing, "missing_asset_404");

        // Branch 5: SPA route fallback
        let spa = serve("/settings".parse::<Uri>().unwrap()).await;
        assert_eq!(spa.status(), StatusCode::OK);
        check_nosniff(&spa, "spa_fallback");
    }
}
