use actix_web::{App, http::StatusCode, test, web};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

use crate::{
    badges::Worn,
    edits::{self, EDIT_PATH, PASSWORD_HEADER},
    owners::BadgeList,
    password::{MOST_WRONG, Password},
    pictures::{Drawing, Picture},
    tests::password::hash,
    util::VISITOR_HEADER,
};

const RIGHT: &str = "a-password-that-is-only-used-by-the-tests";
const PLAYER: &str = "01234567-89ab-cdef-0123-456789abcdef";
const HOME: &str = "192.0.2.1";

struct Server {
    _folder: TempDir,
    badges: web::Data<BadgeList>,
    password: web::Data<Password>,
}

impl Server {
    fn start() -> Server {
        let folder = TempDir::new().unwrap();
        let badges = BadgeList::load(&folder.path().join("badges.db")).unwrap();
        let small = Drawing::new(b"shioriko".into(), 40, 40);
        badges.add("shioriko", Picture { small, big: None }).unwrap();
        let shioriko = Worn::Picture("shioriko".to_owned());
        let player = Uuid::parse_str(PLAYER).unwrap();
        badges.give(player, shioriko).unwrap();
        Server {
            _folder: folder,
            badges: web::Data::new(badges),
            password: web::Data::new(Password::new(hash(RIGHT))),
        }
    }

    async fn send(&self, request: test::TestRequest) -> (StatusCode, String) {
        let app = test::init_service(
            App::new()
                .app_data(self.badges.clone())
                .app_data(self.password.clone())
                .configure(edits::routes),
        )
        .await;
        match test::try_call_service(&app, request.uri(EDIT_PATH).to_request()).await {
            Ok(response) => {
                let status = response.status();
                let body = test::read_body(response).await;
                (status, String::from_utf8_lossy(&body).into_owned())
            }
            Err(error) => (error.as_response_error().status_code(), error.to_string()),
        }
    }

    async fn edit(&self, password: &str, body: &Value) -> (StatusCode, String) {
        self.send(visitor(password).set_json(body)).await
    }
}

fn visitor(password: &str) -> test::TestRequest {
    test::TestRequest::post()
        .insert_header((VISITOR_HEADER, HOME))
        .insert_header((PASSWORD_HEADER, password))
}

fn remove_shioriko() -> Value {
    json!({ "player": PLAYER, "remove": "shioriko" })
}

#[actix_web::test]
async fn removes_a_badge_with_the_password() {
    let server = Server::start();

    let (status, reply) = server.edit(RIGHT, &remove_shioriko()).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply, format!("Removed `shioriko` from `{PLAYER}`."));
    assert_eq!(&*server.badges.list(), "{}");

    let (status, reply) = server.edit(RIGHT, &remove_shioriko()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply, format!("`{PLAYER}` has no badge."));
}

#[actix_web::test]
async fn blocks_guessing_even_with_the_right_password() {
    let server = Server::start();

    for _ in 0..MOST_WRONG {
        let (status, _) = server.edit("wrong", &remove_shioriko()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = server.edit(RIGHT, &remove_shioriko()).await;

    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(server.badges.list().contains("shioriko"));
}

#[actix_web::test]
async fn needs_a_password_and_an_address() {
    let server = Server::start();
    let body = remove_shioriko();

    let no_password = test::TestRequest::post().insert_header((VISITOR_HEADER, HOME));
    let (status, _) = server.send(no_password.set_json(&body)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let no_address = test::TestRequest::post().insert_header((PASSWORD_HEADER, RIGHT));
    let (status, _) = server.send(no_address.set_json(&body)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    assert!(server.badges.list().contains("shioriko"));
}

#[actix_web::test]
async fn checks_the_password_before_reading_anything() {
    let server = Server::start();

    let (status, _) = server.send(visitor("wrong").set_payload("broken")).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[actix_web::test]
async fn refuses_malformed_edits() {
    let server = Server::start();

    for body in [
        json!({ "player": PLAYER }),
        json!({ "player": 1, "badge": "shioriko" }),
        json!({ "player": "../steve", "badge": "shioriko" }),
        json!({ "player": PLAYER, "badge": "dyes40" }),
    ] {
        let (status, _) = server.edit(RIGHT, &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let huge = json!({ "player": PLAYER, "badge": "x".repeat(2000) });
    let (status, _) = server.edit(RIGHT, &huge).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _) = server.send(visitor(RIGHT).set_payload("broken")).await;
    assert!(status.is_client_error());
}

#[actix_web::test]
async fn reads_text_badges() {
    let server = Server::start();

    let wrong_colour = json!({ "player": PLAYER, "text": "hello", "colour": "pink" });
    let (status, reply) = server.edit(RIGHT, &wrong_colour).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(reply, "The colour has to look like #FF66AA.");

    let no_colour = json!({ "player": "../steve", "text": "hello" });
    let (status, reply) = server.edit(RIGHT, &no_colour).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(reply, "That isn't a Minecraft name or UUID.");

    let wrong_style = json!({
        "player": "../steve", "text": "hello", "colour": "#FF66AA", "bold": "yes"
    });
    let (status, _) = server.edit(RIGHT, &wrong_style).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let wrong_player = json!({
        "player": "../steve", "text": "hello", "colour": "#FF66AA", "bold": true
    });
    let (status, reply) = server.edit(RIGHT, &wrong_player).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(reply, "That isn't a Minecraft name or UUID.");
}
