use std::env;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (directory, address) = match arguments.as_slice() {
        [directory] => (directory, "127.0.0.1:8000"),
        [directory, address] => (directory, address.as_str()),
        _ => panic!("usage: opendata-site <directory with rdns/ and lists/> [address]"),
    };
    let listener = TcpListener::bind(address).await.expect("address is free");
    println!("http://{address}");

    let static_files = memory_serve::load!()
        .enable_clean_url(true)
        .fallback(Some("/404.html"))
        .into_router();
    let router = opendata_site::router(directory).merge(static_files);

    axum::serve(listener, router).await.expect("server runs");
}
