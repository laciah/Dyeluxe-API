mod badges;
mod edits;
mod password;
mod pictures;

use std::{
    fs::{self, File},
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread::{self, JoinHandle},
    time::SystemTime,
};

use actix_web::{App, http::StatusCode, test, web};
use tempfile::TempDir;

use crate::{
    builds,
    settings::{Settings, days},
};

const KEY: &str = "a-key-that-is-only-used-by-the-tests";
const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
const VERSION: &str = "26.3";
const FILE_NAME: &str = "dyeluxe-26.3-01234567.jar";
const JAR: &str = "PK\u{3}\u{4}pretend jar";
const BOUNDARY: &str = "build-form";
const KEEP_DAYS: u64 = 14;
const POST_END: &str = "\"flags\":32768}";

fn settings(folder: &Path, webhook: String) -> Settings {
    Settings {
        port: 0,
        key: KEY.to_owned(),
        password: password::hash(KEY),
        folder: folder.to_owned(),
        downloads: "https://example.com/beta".to_owned(),
        webhook,
        keep: days(KEEP_DAYS),
        badges: folder.join("badges.db"),
        bot: None,
    }
}

fn fake_discord(answer: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/webhook", listener.local_addr().unwrap());
    let request = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut received = String::new();
        let mut buffer = [0; 4096];
        while !received.ends_with(POST_END) {
            let amount = stream.read(&mut buffer).unwrap();
            received.push_str(&String::from_utf8_lossy(&buffer[..amount]));
        }
        write!(stream, "HTTP/1.1 {answer}\r\nContent-Length: 0\r\n\r\n").unwrap();
        received
    });
    (address, request)
}

fn form(jar: &str, version: &str) -> String {
    let fields = [
        ("hash", HASH),
        ("version", version),
        ("branch", "main"),
        ("message", "Pirate Token Fixes + Better sounds\n\n- \"quotes\" and ```ticks``` é"),
    ];
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"dyeluxe-1.2.3+26.3.jar\"\r\n\
        Content-Type: application/java-archive\r\n\r\n{jar}\r\n"
    );
    for (name, value) in fields {
        body.push_str(&format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    body.push_str(&format!("--{BOUNDARY}--\r\n"));
    body
}

async fn upload(settings: Settings, key: &str, body: String) -> (StatusCode, String) {
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(settings))
            .configure(builds::routes),
    )
    .await;
    let request = test::TestRequest::post()
        .uri(builds::UPLOAD_PATH)
        .insert_header((builds::KEY_HEADER, key))
        .insert_header((
            "content-type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        ))
        .set_payload(body)
        .to_request();
    match test::try_call_service(&app, request).await {
        Ok(response) => {
            let status = response.status();
            let body = test::read_body(response).await;
            (status, String::from_utf8_lossy(&body).into_owned())
        }
        Err(error) => (error.as_response_error().status_code(), error.to_string()),
    }
}

fn count_files(folder: &TempDir) -> usize {
    fs::read_dir(folder.path()).unwrap().count()
}

#[actix_web::test]
async fn saves_the_jar_and_posts_the_link() {
    let folder = TempDir::new().unwrap();
    let (webhook, request) = fake_discord("204 No Content");
    let (status, body) = upload(settings(folder.path(), webhook), KEY, form(JAR, VERSION)).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(&format!("https://example.com/beta/{FILE_NAME}")));
    assert_eq!(count_files(&folder), 1);
    assert_eq!(
        fs::read_to_string(folder.path().join(FILE_NAME)).unwrap(),
        JAR
    );

    let post = request.join().unwrap();
    assert!(post.contains(&format!("https://example.com/beta/{FILE_NAME}")));
    assert!(post.contains(&format!("laciah/Dyeluxe/commit/{HASH}")));
    assert!(post.contains("with_components=true"));
    assert!(post.contains("## Dyeluxe 1.2.3\\n-# Beta for Minecraft 26.3\""));
    assert!(post.contains("\"accent_color\":13895688"));
    assert!(post.contains("\"allowed_mentions\":{\"parse\":[]}"));
    assert!(post.contains("```diff\\n+ Pirate Token Fixes\\n+ Better sounds\\n+ \\\"quotes"));
    assert!(post.contains("-# Sangria Dye • [01234567](https://github.com"));
    assert!(post.contains("'''ticks'''"));
}

#[actix_web::test]
async fn says_when_discord_fails_but_keeps_the_jar() {
    let folder = TempDir::new().unwrap();
    let (webhook, _request) = fake_discord("404 Not Found");
    let (status, _) = upload(settings(folder.path(), webhook), KEY, form(JAR, VERSION)).await;

    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(folder.path().join(FILE_NAME).exists());
}

#[actix_web::test]
async fn refuses_a_wrong_key() {
    let folder = TempDir::new().unwrap();
    for key in ["", "wrong", "b-key-that-is-only-used-by-the-tests"] {
        let settings = settings(folder.path(), String::new());
        let (status, _) = upload(settings, key, form(JAR, VERSION)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(count_files(&folder), 0);
}

#[actix_web::test]
async fn refuses_wrong_files_and_versions() {
    let folder = TempDir::new().unwrap();
    for (jar, version) in [("not a jar", VERSION), (JAR, "../../escape"), (JAR, "")] {
        let settings = settings(folder.path(), String::new());
        let (status, _) = upload(settings, KEY, form(jar, version)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(count_files(&folder), 0);
}

#[actix_web::test]
async fn removes_only_old_builds() {
    let folder = TempDir::new().unwrap();
    let old = SystemTime::now() - days(KEEP_DAYS + 1);
    for name in ["dyeluxe-old.jar", "something-else.txt"] {
        let file = File::create(folder.path().join(name)).unwrap();
        file.set_modified(old).unwrap();
    }
    File::create(folder.path().join("dyeluxe-new.jar")).unwrap();

    builds::cleanup(&settings(folder.path(), String::new()));

    assert!(!folder.path().join("dyeluxe-old.jar").exists());
    assert!(folder.path().join("something-else.txt").exists());
    assert!(folder.path().join("dyeluxe-new.jar").exists());
}
