//! Small public provider avatars. No provider credentials leave their adapter.
use std::{
    io::{Cursor, Read},
    time::Duration,
};

pub fn png(url: &str) -> Result<Vec<u8>, String> {
    fetch(url, 5)
}

/// [`png`] from that very address: a redirect to another host is not followed.
pub fn png_here(url: &str) -> Result<Vec<u8>, String> {
    fetch(url, 0)
}

fn fetch(url: &str, redirects: u32) -> Result<Vec<u8>, String> {
    let parsed = url::Url::parse(url).map_err(|_| "Invalid avatar URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Invalid avatar URL".into());
    }
    let response = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(8))
        .redirects(redirects)
        .build()
        .get(url)
        .set("User-Agent", "zptah")
        .call()
        .map_err(|_| "Avatar unavailable".to_string())?;
    let mut bytes = vec![];
    response
        .into_reader()
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Avatar unavailable".to_string())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Avatar is too large".into());
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Invalid avatar".to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| "Invalid avatar".to_string())?
        .thumbnail(64, 64)
        .into_rgba8();
    crate::project_appearance::png_bytes(image)
}

#[cfg(test)]
mod redirect_tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn a_picture_is_never_fetched_from_where_it_redirects() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: http://{address}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            drop(stream);
            listener.set_nonblocking(true).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            listener.accept().is_ok()
        });
        assert!(png_here(&format!("http://{address}/a.png")).is_err());
        assert!(!server.join().unwrap(), "a second request was made");
    }
}
