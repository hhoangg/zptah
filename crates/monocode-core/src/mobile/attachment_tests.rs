use super::*;
use image::{Rgb, RgbImage, Rgba, RgbaImage};

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, |x, y| Rgb([x as u8, y as u8, 90]));
    bytes(image.into(), ImageFormat::Png)
}
fn bytes(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, format).unwrap();
    out.into_inner()
}
/// The manifest the app stores for `paths`, sizes included.
fn manifest(paths: &[&Path]) -> String {
    let mut transcript = crate::transcript::Transcript::default();
    let paths: Vec<PathBuf> = paths.iter().map(|path| path.to_path_buf()).collect();
    transcript.attach_files(&paths);
    transcript.rows[0].text.clone()
}
fn decoded(reply: &Value) -> DynamicImage {
    let data = STANDARD.decode(reply["data"].as_str().unwrap()).unwrap();
    assert!(data.len() <= MAX_JPEG_BYTES);
    assert_eq!(image::guess_format(&data).unwrap(), ImageFormat::Jpeg);
    image::load_from_memory(&data).unwrap()
}
/// Refused with `code`, and the text says nothing about where the file is.
fn refused(manifest: &str, dir: &Path, code: Code) -> String {
    let failure = render(manifest, 0, MAX_SIDE).unwrap_err();
    assert_eq!(failure.code.as_deref(), Some(code.as_str()));
    assert!(!failure.error.contains(&*dir.to_string_lossy()));
    assert!(!failure.error.contains(['/', '\\']), "{}", failure.error);
    failure.error
}

#[test]
fn a_picture_is_scaled_to_the_side_asked_for_and_sent_as_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, png(2400, 1200)).unwrap();
    let files = manifest(&[&path]);
    let reply = render(&files, 0, MAX_SIDE).unwrap();
    assert_eq!(reply["name"], "shot.png");
    assert_eq!(reply["mime"], "image/jpeg");
    assert_eq!(
        (&reply["width"], &reply["height"]),
        (&json!(1600), &json!(800))
    );
    let image = decoded(&reply);
    assert_eq!((image.width(), image.height()), (1600, 800));
    assert!(!reply.to_string().contains(&*dir.path().to_string_lossy()));

    let small = decoded(&render(&files, 0, 200).unwrap());
    assert_eq!((small.width(), small.height()), (200, 100));
    // A small picture is not enlarged.
    std::fs::write(&path, png(40, 30)).unwrap();
    let image = decoded(&render(&manifest(&[&path]), 0, MAX_SIDE).unwrap());
    assert_eq!((image.width(), image.height()), (40, 30));
}

#[test]
fn a_noisy_picture_still_fits_the_reply_limit() {
    let mut seed = 7u32;
    let image = RgbImage::from_fn(1600, 1600, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        Rgb([(seed >> 8) as u8, (seed >> 16) as u8, (seed >> 24) as u8])
    });
    let (jpeg, ..) = shrink(&bytes(image.into(), ImageFormat::Png), MAX_SIDE).unwrap();
    assert!(jpeg.len() <= MAX_JPEG_BYTES);
}

#[test]
fn transparency_is_put_on_white_and_a_photo_is_turned_upright() {
    let clear = RgbaImage::from_pixel(20, 20, Rgba([0, 0, 0, 0]));
    let (jpeg, ..) = shrink(&bytes(clear.into(), ImageFormat::Png), MAX_SIDE).unwrap();
    let pixel = image::load_from_memory(&jpeg).unwrap().into_rgb8();
    assert!(pixel.get_pixel(10, 10).0.iter().all(|c| *c > 250));

    // An Exif block (orientation 6: turn right) right after the start of the JPEG.
    let plain = bytes(RgbImage::new(40, 20).into(), ImageFormat::Jpeg);
    let mut exif =
        b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
    let mut photo = plain[..2].to_vec();
    photo.extend([0xff, 0xe1]);
    photo.extend((exif.len() as u16 + 2).to_be_bytes());
    photo.append(&mut exif);
    photo.extend(&plain[2..]);
    let (jpeg, width, height) = shrink(&photo, MAX_SIDE).unwrap();
    assert_eq!((width, height), (20, 40));
    assert!(!jpeg.windows(4).any(|w| w == b"Exif"));
}

#[test]
fn a_file_that_is_gone_or_changed_is_refused_without_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    std::fs::write(&path, png(30, 30)).unwrap();
    let files = manifest(&[&path]);
    std::fs::write(&path, png(90, 90)).unwrap();
    let text = refused(&files, dir.path(), Code::NotFound);
    assert_eq!(text, "This attachment changed after it was sent");
    std::fs::remove_file(&path).unwrap();
    let text = refused(&files, dir.path(), Code::NotFound);
    assert_eq!(text, "This attachment is no longer on the computer");
    // A folder in its place.
    std::fs::create_dir(&path).unwrap();
    refused(&files, dir.path(), Code::NotFound);
}

#[test]
fn a_link_in_place_of_the_file_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret.png");
    std::fs::write(&secret, png(30, 30)).unwrap();
    let path = dir.path().join("a.png");
    std::fs::copy(&secret, &path).unwrap();
    // Same size, so only the link itself can be what refuses it.
    let files = manifest(&[&path]);
    assert!(render(&files, 0, MAX_SIDE).is_ok());
    std::fs::remove_file(&path).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, &path).unwrap();
    // Windows lets only some accounts make links (developer mode or an administrator).
    #[cfg(windows)]
    if std::os::windows::fs::symlink_file(&secret, &path).is_err() {
        assert!(std::env::var_os("CI").is_none(), "CI must run this test");
        eprintln!("skipped: this account may not create symbolic links");
        return;
    }
    refused(&files, dir.path(), Code::NotFound);
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_the_file_does_not_hang() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` is a valid C string that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let files = json!([{"path": path, "name": "a.png", "kind": "image"}]).to_string();
    refused(&files, dir.path(), Code::NotFound);
}

#[test]
fn an_oversized_file_and_a_decompression_bomb_are_refused_before_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    File::create(&path)
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    refused(&manifest(&[&path]), dir.path(), Code::TooLarge);

    // A tiny PNG whose header claims 60000 x 60000 pixels.
    let mut bomb = png(1, 1);
    bomb[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    let crc = crc32(&bomb[12..29]);
    bomb[29..33].copy_from_slice(&crc.to_be_bytes());
    std::fs::write(&path, &bomb).unwrap();
    refused(&manifest(&[&path]), dir.path(), Code::TooLarge);
}
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// The canvas says 1 x 1; the frame inside says 16383 x 16383.
#[test]
fn a_webp_frame_larger_than_its_canvas_is_refused_before_decoding() {
    let mut vp8 = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a];
    vp8.extend([0xff, 0x3f, 0xff, 0x3f]);
    let vp8l = [0x2f, 0xff, 0xff, 0xff, 0x0f];
    let chunk = |name: &[u8], body: &[u8]| {
        let mut out = name.to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out.resize(out.len() + body.len() % 2, 0);
        out
    };
    // An animation frame of 16383 x 16383, and one whose inner chunk claims to go on past it.
    let mut head = vec![0; 16];
    head[6..12].copy_from_slice(&[0xfe, 0x3f, 0, 0xfe, 0x3f, 0]);
    let animated = chunk(b"ANMF", &[head.clone(), chunk(b"VP8 ", &vp8)].concat());
    let past = [head, b"JUNK".to_vec(), vec![0xff; 4]].concat();
    let hidden = [chunk(b"ANMF", &past), chunk(b"VP8 ", &vp8)].concat();
    // A frame that is not the size its animation frame declares.
    let unequal = chunk(b"ANMF", &[vec![0; 16], chunk(b"VP8 ", &vp8)].concat());
    // The picture under another name, behind its transparency.
    let inner = [chunk(b"ALPH", &[0; 2]), chunk(b"JUNK", &vp8)].concat();
    let renamed = chunk(b"ANMF", &[vec![0; 16], inner].concat());
    for (frame, code) in [
        (chunk(b"VP8 ", &vp8), "too_large"),
        (chunk(b"VP8L", &vp8l), "too_large"),
        (animated, "too_large"),
        (hidden, "unsupported_target"),
        (unequal, "unsupported_target"),
        (renamed, "unsupported_target"),
    ] {
        let body = [b"WEBP".to_vec(), chunk(b"VP8X", &[0; 10]), frame].concat();
        let file = chunk(b"RIFF", &body);
        let failure = shrink(&file, MAX_SIDE).unwrap_err();
        assert_eq!(failure.code.as_deref(), Some(code));
    }
    // An ordinary one is read.
    let plain = bytes(RgbImage::new(30, 20).into(), ImageFormat::WebP);
    let (_, width, height) = shrink(&plain, MAX_SIDE).unwrap();
    assert_eq!((width, height), (30, 20));
    // So is the same picture as an animation of one frame.
    let mut canvas = vec![2, 0, 0, 0, 29, 0, 0, 19, 0, 0];
    let mut head = vec![0; 16];
    head[6..12].copy_from_slice(&canvas[4..10]);
    let frame = chunk(b"ANMF", &[head, plain[12..].to_vec()].concat());
    canvas = chunk(b"VP8X", &canvas);
    let body = [b"WEBP".to_vec(), canvas, chunk(b"ANIM", &[0; 6]), frame].concat();
    let (_, width, height) = shrink(&chunk(b"RIFF", &body), MAX_SIDE).unwrap();
    assert_eq!((width, height), (30, 20));
}

#[test]
fn a_progressive_jpeg_has_a_lower_pixel_limit() {
    let plain = bytes(RgbImage::new(16, 16).into(), ImageFormat::Jpeg);
    assert!(!takes_two_copies(&plain));
    // The same header, marked progressive and 6000 x 6000: 36 megapixels.
    let at = plain.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    let mut large = plain.clone();
    large[at + 5..at + 9].copy_from_slice(&[0x17, 0x70, 0x17, 0x70]);
    large[at + 1] = 0xc2;
    assert!(takes_two_copies(&large));
    let failure = shrink(&large, MAX_SIDE).unwrap_err();
    assert_eq!(failure.code.as_deref(), Some("too_large"));
    // Stray bytes that hide the real header, and a first scan without every component.
    let stray = [&plain[..2], &[0xff, 0], &large[2..]].concat();
    assert!(takes_two_copies(&stray));
    let mut split = plain.clone();
    let scan = plain.windows(2).position(|w| w == [0xff, 0xda]).unwrap();
    split[scan + 4] = 1;
    assert!(takes_two_copies(&split));
    for odd in [&[][..], &plain[..8], b"\xff\xd8nothing"] {
        assert!(takes_two_copies(odd));
    }
}

#[test]
fn a_broken_picture_and_other_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    let whole = png(64, 64);
    for broken in [&b"not a picture"[..], &whole[..whole.len() / 2], &[]] {
        std::fs::write(&path, broken).unwrap();
        let text = refused(&manifest(&[&path]), dir.path(), Code::UnsupportedTarget);
        assert_eq!(text, "This picture could not be read");
    }
    // Another picture format under a png name is not decoded.
    std::fs::write(&path, bytes(RgbImage::new(2, 2).into(), ImageFormat::Bmp)).unwrap();
    refused(&manifest(&[&path]), dir.path(), Code::UnsupportedTarget);

    let note = dir.path().join("notes.txt");
    std::fs::write(&note, "private words").unwrap();
    let text = refused(&manifest(&[&note]), dir.path(), Code::UnsupportedTarget);
    assert_eq!(text, "Only pictures can be opened here");
}

#[test]
fn only_a_stored_local_attachment_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let relative = json!([{"path": "a.png", "kind": "image"}]).to_string();
    refused(&relative, dir.path(), Code::UnsupportedTarget);
    // A remote Host's picture is not on this computer.
    let host = "remote-attachment://host/session/id?size=3";
    for file in [
        json!({"path": host, "mimeType": "image/png"}),
        json!({"data": host, "mimeType": "image/png"}),
    ] {
        refused(
            &json!([file]).to_string(),
            dir.path(),
            Code::UnsupportedTarget,
        );
    }
    // Pixels kept in the message itself need no file.
    let inline =
        json!([{"name": "in.png", "mimeType": "image/png", "data": STANDARD.encode(png(8, 8))}]);
    assert_eq!(
        render(&inline.to_string(), 0, MAX_SIDE).unwrap()["width"],
        8
    );
    // Without a name it answers with the one the message is listed with.
    let unnamed = json!([{"mimeType": "image/png", "data": STANDARD.encode(png(8, 8))}]);
    assert_eq!(
        render(&unnamed.to_string(), 0, MAX_SIDE).unwrap()["name"],
        "Image"
    );
    // Outside the list, or no list at all.
    for (files, index) in [(inline.to_string(), 1), ("[]".into(), 0), ("{".into(), 0)] {
        let failure = render(&files, index, MAX_SIDE).unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("not_found"));
    }
}

#[test]
fn names_are_short_base_names() {
    assert_eq!(display_name("/Users/me/private/a b.png"), "a b.png");
    assert_eq!(display_name(r"C:\Users\me\a.png"), "a.png");
    assert_eq!(display_name("x\u{202e}gnp.exe\n"), "xgnp.exe");
    assert_eq!(display_name("dir/"), "Attachment");
    let sent = format!("mobile-{}-IMG 1.jpg", "0af".repeat(11).split_at(32).0);
    assert_eq!(display_name(&sent), "IMG 1.jpg");
    assert_eq!(display_name("mobile-plan.png"), "mobile-plan.png");
    assert_eq!(
        display_name(&"é".repeat(500)).chars().count(),
        MAX_NAME_CHARS
    );
    assert_eq!(
        entry("/x/a.pdf", false),
        json!({"name": "a.pdf", "kind": "file"})
    );
}

#[test]
fn a_request_names_a_message_and_a_position_only() {
    let ask = |params: Value| Ask::parse(&params);
    let whole = json!({"turnId": "t4", "itemId": "r5", "index": 1, "path": "/etc/passwd"});
    let parsed = ask(whole).unwrap();
    assert_eq!(
        parsed,
        Ask {
            page: None,
            row: 5,
            index: 1,
            side: MAX_SIDE
        }
    );
    let old = ask(json!({"turnId": "p42t0", "itemId": "r0", "index": 0, "maxSide": 1})).unwrap();
    assert_eq!(
        old,
        Ask {
            page: Some(42),
            row: 0,
            index: 0,
            side: MIN_SIDE
        }
    );
    let big = ask(json!({"turnId": "t0", "itemId": "r0", "index": 0, "maxSide": 99_999})).unwrap();
    assert_eq!(big.side, MAX_SIDE);
    for bad in [
        json!({"itemId": "r5", "index": 0}),
        json!({"turnId": "t4", "itemId": "/etc/passwd", "index": 0}),
        json!({"turnId": "t4", "itemId": "r3", "index": 0}),
        json!({"turnId": "p4", "itemId": "r3", "index": 0}),
        json!({"turnId": "t4", "itemId": "r5"}),
        json!({"turnId": "t4", "itemId": "r5", "index": -1}),
        json!({"turnId": "t4", "itemId": "r5", "index": 0, "maxSide": "big"}),
    ] {
        assert!(ask(bad.clone()).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn only_a_few_pictures_are_decoded_at_once() {
    let held: Vec<_> = [slot().await, slot().await].into();
    assert_eq!(held.len(), PARALLEL);
    let third = tokio::time::timeout(std::time::Duration::from_millis(20), slot()).await;
    assert!(third.is_err());
    drop(held);
    assert!(slot().await.is_some());
}
