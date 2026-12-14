use axum::{
    Json, Router,
    extract::{Path, Request},
    http::{HeaderName, header::CACHE_CONTROL},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use memchr::memmem;
use serde_json::json;
use std::{
    fs::File,
    io::{self, Read},
    net::Ipv4Addr,
    path::PathBuf,
};
use tokio::{sync::Semaphore, task::spawn_blocking};
use tower::ServiceExt;
use tower_http::services::ServeDir;

const DAY: &str =
    "public, max-age=86400, stale-while-revalidate=86400, stale-if-error=604800";
const HOUR: &str =
    "public, max-age=3600, stale-while-revalidate=86400, stale-if-error=604800";
const MINUTES: &str =
    "public, max-age=300, stale-while-revalidate=300, stale-if-error=86400";
const CHUNK_SIZE: u64 = 64 * 1024;

static LOOKUPS: Semaphore = Semaphore::const_new(4);

pub fn router(directory: impl Into<PathBuf>) -> Router {
    let directory: PathBuf = directory.into();
    let files = ServeDir::new(&directory).append_index_html_on_directories(false);
    let dataset = get(move |request: Request| serve(files, request));
    Router::new()
        .route(
            "/rdns/lookup/{address}",
            get(move |Path(address)| lookup(directory, address)),
        )
        .route("/rdns/{*path}", dataset.clone())
        .route("/lists/{*path}", dataset)
        .route("/abuse/ips.json", get(|| moved("/lists/abuse.json")))
        .route("/crawlers/ips.json", get(|| moved("/lists/crawlers.json")))
}

fn cached(duration: &'static str) -> [(HeaderName, &'static str); 1] {
    [(CACHE_CONTROL, duration)]
}

async fn moved(path: &str) -> Redirect {
    Redirect::permanent(path)
}

async fn serve(files: ServeDir, request: Request) -> Response {
    let is_block = request.uri().path().ends_with(".zst");
    let response = files.oneshot(request).await.into_response();
    if !response.status().is_success() {
        return response;
    }
    (cached(if is_block { DAY } else { MINUTES }), response).into_response()
}

async fn lookup(directory: PathBuf, address: Ipv4Addr) -> impl IntoResponse {
    let permit = LOOKUPS.acquire().await;
    let names = spawn_blocking(move || {
        let _permit = permit;
        names(directory, address)
    });
    let names = names.await;
    let names = names.ok().and_then(Result::ok).unwrap_or_default();
    let cache = cached(if names.is_empty() { HOUR } else { DAY });
    (cache, Json(json!({ "ip": address, "ptr": names })))
}

fn names(directory: PathBuf, address: Ipv4Addr) -> io::Result<Vec<String>> {
    let [first, second, ..] = address.octets();
    let block = directory.join(format!("rdns/v4/{first}/{second}.tsv.zst"));
    let records = records_until(address, File::open(block)?)?;

    let line_start = format!("\n{address}\t");
    let Some(first) = memmem::find(&records, line_start.as_bytes()) else {
        return Ok(Vec::new());
    };
    let records = String::from_utf8_lossy(&records[first + 1..]);
    let names = records
        .lines()
        .map_while(|line| line.strip_prefix(&line_start[1..]));
    Ok(names.map(String::from).collect())
}

fn records_until(address: Ipv4Addr, sorted_block: File) -> io::Result<Vec<u8>> {
    let mut decoder = zstd::Decoder::new(sorted_block)?;
    let mut records = vec![b'\n'];
    while decoder
        .by_ref()
        .take(CHUNK_SIZE)
        .read_to_end(&mut records)?
        > 0
    {
        if last_address(&records).is_some_and(|last| last > address) {
            break;
        }
    }
    Ok(records)
}

fn last_address(records: &[u8]) -> Option<Ipv4Addr> {
    let line = records.rsplit(|byte| *byte == b'\n').nth(1)?;
    let address = line.split(|byte| *byte == b'\t').next()?;
    str::from_utf8(address).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::StatusCode,
    };
    use std::fs;

    async fn get_from(site: &Router, path: &str) -> (StatusCode, String, String) {
        let request = Request::get(path).body(Body::empty()).unwrap();
        let response = site.clone().oneshot(request).await.unwrap();
        let headers = response.headers();
        let cache = headers
            .get("cache-control")
            .map(|value| value.to_str().unwrap());
        let cache = cache.unwrap_or_default().to_string();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, cache, String::from_utf8_lossy(&body).into())
    }

    #[test]
    fn every_address_of_a_large_block_is_found() {
        let directory = std::env::temp_dir().join("opendata-site-large-block");
        fs::create_dir_all(directory.join("rdns/v4/8")).unwrap();
        let addresses = || (0..=u16::MAX).map(u16::to_be_bytes).step_by(7);
        let address = |[third, fourth]: [u8; 2]| Ipv4Addr::new(8, 9, third, fourth);
        let records = addresses().map(address);
        let records = records.map(|ip| format!("{ip}\ta.{ip}.test\n{ip}\tb.{ip}.test\n"));
        let records = records.collect::<String>();
        let block = zstd::encode_all(records.as_bytes(), 3).unwrap();
        fs::write(directory.join("rdns/v4/8/9.tsv.zst"), block).unwrap();

        for ip in addresses()
            .step_by(50)
            .chain([[0, 0], [255, 254]])
            .map(address)
        {
            let expected = vec![format!("a.{ip}.test"), format!("b.{ip}.test")];
            let is_listed = u16::from_be_bytes([ip.octets()[2], ip.octets()[3]]) % 7 == 0;
            let expected = if is_listed { expected } else { Vec::new() };
            assert_eq!(names(directory.clone(), ip).unwrap(), expected, "{ip}");
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn datasets_and_lookups_come_from_disk() {
        let directory = std::env::temp_dir().join("opendata-site-test");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("rdns/v4/8")).unwrap();
        let records = "8.8.8.8\tdns.google\n8.8.8.80\tother\n";
        let block = zstd::encode_all(records.as_bytes(), 3).unwrap();
        fs::write(directory.join("rdns/v4/8/8.tsv.zst"), block).unwrap();
        let site = router(&directory);

        let (_, cache, body) = get_from(&site, "/rdns/lookup/8.8.8.8").await;
        assert_eq!(body, r#"{"ip":"8.8.8.8","ptr":["dns.google"]}"#);
        assert_eq!(cache, DAY);
        let (_, cache, body) = get_from(&site, "/rdns/lookup/9.9.9.9").await;
        assert_eq!(body, r#"{"ip":"9.9.9.9","ptr":[]}"#);
        assert_eq!(cache, HOUR);

        let invalid = get_from(&site, "/rdns/lookup/nonsense").await;
        assert_eq!(invalid.0, StatusCode::BAD_REQUEST);
        assert_eq!(get_from(&site, "/rdns/v4/8/8.tsv.zst").await.1, DAY);
        let missing = get_from(&site, "/rdns/v4/8/9.tsv.zst").await;
        assert_eq!((missing.0, missing.1.as_str()), (StatusCode::NOT_FOUND, ""));
        let moved = get_from(&site, "/abuse/ips.json").await;
        assert_eq!(moved.0, StatusCode::PERMANENT_REDIRECT);
        fs::remove_dir_all(directory).unwrap();
    }
}
