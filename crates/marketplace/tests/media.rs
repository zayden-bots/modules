use marketplace::Problem;
use marketplace::fields::{MAX_BYTES, Media, Upload, check_media};

const fn file<'a>(name: &'a str, kind: &'a str, size: u64) -> Upload<'a> {
    Upload { name, content_type: Some(kind), size }
}

const VIDEO: Upload<'static> = file("a.mp4", "video/mp4", 1000);
const PHOTO: Upload<'static> = file("b.jpg", "image/jpeg", 1000);
const LINK: &str = "https://youtu.be/abc";

#[test]
fn a_file_or_a_link_is_enough() {
    assert_eq!(
        check_media(&[PHOTO, VIDEO], "", false),
        Ok(Media { video: Some(1), others: vec![0], link: None })
    );
    assert_eq!(
        check_media(&[], &format!(" {LINK} "), false),
        Ok(Media { video: None, others: vec![], link: Some(LINK.to_owned()) })
    );
    assert_eq!(
        check_media(&[VIDEO], LINK, false),
        Ok(Media { video: Some(0), others: vec![], link: Some(LINK.to_owned()) })
    );
}

#[test]
fn a_photo_is_not_a_video() {
    assert_eq!(check_media(&[], "", false), Err(Problem::NoVideo));
    assert_eq!(check_media(&[PHOTO], " ", false), Err(Problem::NoVideo));
}

#[test]
fn a_second_video_goes_with_the_other_files() {
    let media = check_media(&[VIDEO, VIDEO], "", false).unwrap();

    assert_eq!((media.video, media.others), (Some(0), vec![1]));
}

#[test]
fn links_have_to_be_plain_and_secure() {
    for link in [
        "http://youtu.be/abc",
        "youtu.be/abc",
        "https://localhost/a",
        "https://.",
        "https://youtube.com@evil.example/a",
        "https://youtu.be/a b",
        "https://youtu.be/a\n@everyone",
        "https://youtu.be/<@1>",
        "https://youtu.be\\evil.example",
        "javascript:alert(1)",
        "https://youtube.com\u{2215}watch.evil.example/a",
        "https://youtu.be/\u{202e}4pm.a",
        "https://cdn.discordapp.com./attachments/1/2/a.mp4",
    ] {
        assert_eq!(check_media(&[], link, false), Err(Problem::BadLink), "{link}");
    }
}

#[test]
fn a_link_to_a_file_on_discord_is_refused() {
    let link = "https://cdn.discordapp.com/attachments/1/2/a.mp4?ex=1";

    assert_eq!(check_media(&[], link, false), Err(Problem::DiscordLink));
}

#[test]
fn a_link_holds_no_address() {
    let link = "https://example.com/?to=me@example.com";
    let name = "https://www.tiktok.com/@some.name/video/123";

    assert_eq!(check_media(&[], link, false), Err(Problem::Email("Video link")));
    assert!(check_media(&[], name, false).is_ok());
}

#[test]
fn the_video_and_the_rest_have_a_limit_each() {
    let big = |kind| file("big", kind, MAX_BYTES);
    let bigger = file("big", "video/mp4", MAX_BYTES + 1);

    assert!(check_media(&[big("video/mp4"), big("image/png")], "", false).is_ok());
    assert_eq!(check_media(&[bigger], "", false), Err(Problem::VideoTooLarge));
    assert_eq!(
        check_media(&[VIDEO, big("image/png"), PHOTO], "", false),
        Err(Problem::FilesTooLarge)
    );
}

#[test]
fn other_kinds_of_files_are_refused() {
    let names = |upload| check_media(&[VIDEO, upload], "", false);

    for kind in ["application/zip", "text/html; charset=utf-8", "audio/mpeg", ""] {
        let refused = Err(Problem::FileType("x".to_owned()));
        assert_eq!(names(file("x", kind, 1)), refused, "{kind}");
    }
    let unknown = Upload { name: "x", content_type: None, size: 1 };
    assert_eq!(names(unknown), Err(Problem::FileType("x".to_owned())));

    for kind in ["application/pdf", "text/plain; charset=utf-8", "IMAGE/PNG"] {
        assert!(names(file("x", kind, 1)).is_ok(), "{kind}");
    }
}

#[test]
fn drives_need_a_file_besides_the_video() {
    assert_eq!(check_media(&[VIDEO], "", true), Err(Problem::NoDriveFile));
    assert_eq!(check_media(&[], LINK, true), Err(Problem::NoDriveFile));
    assert!(check_media(&[VIDEO, PHOTO], "", true).is_ok());
    assert!(check_media(&[PHOTO], LINK, true).is_ok());
}
