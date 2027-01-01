use std::{fs, io, path::Path};

use actix_web::{
    App,
    http::{Method, StatusCode},
    test, web,
};
use serde_json::{Value, json};
use serenity::all::{GuildId, UserId};
use tempfile::TempDir;
use uuid::Uuid;

use crate::{
    badges::TextBadge,
    bot::{self, Bot},
    edits::{self, Problem, Swap, give_badge, give_text, remove_badge},
    owners::BadgeList,
    pictures::{Drawing, Picture},
    players::{self, Player, Search},
    uploads::Reply,
    visits,
};

const PLAYER: &str = "01234567-89ab-cdef-0123-456789abcdef";
const SAME_PLAYER_WITHOUT_DASHES: &str = "0123456789ABCDEF0123456789ABCDEF";
const PICTURES: [&str; 2] = ["shioriko", "kachimachi"];
const SHIORIKO: &str = "{\"01234567-89ab-cdef-0123-456789abcdef\":\"shioriko\"}";

fn load(folder: &Path) -> BadgeList {
    let badges = BadgeList::load(&folder.join("badges.db")).unwrap();
    for name in PICTURES {
        let small = Drawing::new(name.into(), 40, 40);
        badges.add(name, Picture { small, big: None }).unwrap();
    }
    badges
}

fn steve() -> Player {
    Player {
        id: Uuid::parse_str(PLAYER).unwrap(),
        name: "Steve".to_owned(),
    }
}

fn known(_: &Search) -> io::Result<Option<Player>> {
    Ok(Some(steve()))
}

fn unknown(_: &Search) -> io::Result<Option<Player>> {
    Ok(None)
}

fn unreachable(_: &Search) -> io::Result<Option<Player>> {
    Err(io::Error::other("no connection"))
}

fn give(badges: &BadgeList, badge: &str) -> String {
    answer(give_badge(badges, "Steve", badge, known))
}

fn remove(badges: &BadgeList, badge: &str) -> String {
    answer(remove_badge(badges, "Steve", badge, known))
}

fn answer(result: Result<String, Problem>) -> String {
    result.unwrap_or_else(|problem| problem.to_string())
}

fn hello() -> TextBadge {
    TextBadge {
        text: "Hello, \"you\"".to_owned(),
        colour: "#FF66AA".to_owned(),
        bold: true,
        strikethrough: true,
        ..TextBadge::default()
    }
}

fn shown(badges: &BadgeList) -> Value {
    let list: Value = serde_json::from_str(&badges.list()).unwrap();
    list[PLAYER].clone()
}

#[actix_web::test]
async fn puts_on_and_takes_off_every_badge() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());

    for badge in PICTURES {
        let on = give(&badges, badge);
        assert_eq!(on, format!("`Steve` now wears `{badge}`."));
        assert_eq!(shown(&badges), badge);
        assert_eq!(shown(&load(folder.path())), badge);

        let off = remove(&badges, badge);
        assert_eq!(off, format!("Removed `{badge}` from `Steve`."));
        assert_eq!(&*badges.list(), "{}");
        assert_eq!(&*load(folder.path()).list(), "{}");
    }
}

#[actix_web::test]
async fn warns_about_the_badge_a_player_already_wears() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    give(&badges, "shioriko");
    let warning = "`Steve` already wears `shioriko`. Nothing was changed.";

    for badge in ["kachimachi", "shioriko"] {
        assert_eq!(give(&badges, badge), warning);
    }
    let text = give_text(&badges, "Steve", hello(), known);
    assert_eq!(answer(text), warning);
    assert_eq!(&*badges.list(), SHIORIKO);
    assert_eq!(&*load(folder.path()).list(), SHIORIKO);
}

fn offer(result: Result<String, Problem>) -> Swap {
    match result {
        Err(Problem::AlreadyWears(swap)) => *swap,
        other => panic!("{other:?}"),
    }
}

#[actix_web::test]
async fn replaces_every_kind_of_badge() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    give(&badges, "shioriko");

    let swap = offer(give_badge(&badges, "Steve", "kachimachi", known));
    assert_eq!(
        answer(edits::replace(&badges, swap)),
        "`Steve` now wears `kachimachi` instead of `shioriko`."
    );
    assert_eq!(shown(&badges), "kachimachi");
    assert_eq!(shown(&load(folder.path())), "kachimachi");

    let swap = offer(give_text(&badges, "Steve", hello(), known));
    assert_eq!(
        answer(edits::replace(&badges, swap)),
        "`Steve` now wears the text `Hello, \"you\"` instead of `kachimachi`."
    );
    assert_eq!(shown(&badges)["colour"], "#FF66AA");
    assert_eq!(shown(&load(folder.path())), shown(&badges));

    let swap = offer(give_badge(&badges, "Steve", "shioriko", known));
    edits::replace(&badges, swap).unwrap();
    assert_eq!(&*badges.list(), SHIORIKO);
    assert_eq!(&*load(folder.path()).list(), SHIORIKO);
}

#[actix_web::test]
async fn only_replaces_the_badge_it_asked_about() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    give(&badges, "shioriko");
    let late = offer(give_badge(&badges, "Steve", "kachimachi", known));
    let gone = offer(give_badge(&badges, "Steve", "kachimachi", known));
    remove(&badges, "shioriko");
    give_text(&badges, "Steve", hello(), known).unwrap();

    let again = offer(edits::replace(&badges, late));
    assert_eq!(
        again.ask(),
        "`Steve` already wears the text `Hello, \"you\"`. Replace it with `kachimachi`?"
    );
    assert_eq!(shown(&badges)["text"], "Hello, \"you\"");

    remove(&badges, "text");
    badges.delete("kachimachi").unwrap();
    assert_eq!(edits::replace(&badges, gone), Err(Problem::WrongBadge));
    assert_eq!(&*badges.list(), "{}");
}

#[actix_web::test]
async fn only_offers_to_replace_a_different_badge() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    let given = give_badge(&badges, "Steve", "shioriko", known);
    assert_eq!(
        bot::explain(given),
        Reply::new("`Steve` now wears `shioriko`.")
    );

    let same = bot::explain(give_badge(&badges, "Steve", "shioriko", known));
    assert_eq!(
        same,
        Reply::new("`Steve` already wears `shioriko`. Nothing was changed.")
    );
    let other = bot::explain(give_badge(&badges, "Steve", "kachimachi", known));
    assert_eq!(
        other.text,
        "`Steve` already wears `shioriko`. Replace it with `kachimachi`?"
    );
    assert!(other.swap.is_some());
    let wrong = bot::explain(give_badge(&badges, "Steve", "frog", known));
    assert_eq!(wrong, Reply::new(Problem::WrongBadge.to_string()));
}

#[actix_web::test]
async fn only_removes_the_badge_a_player_wears() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    assert_eq!(remove(&badges, "shioriko"), "`Steve` has no badge.");
    give(&badges, "shioriko");

    for other in ["kachimachi", "text"] {
        assert_eq!(
            remove(&badges, other),
            "`Steve` wears `shioriko`. Nothing was changed."
        );
    }
    assert_eq!(&*badges.list(), SHIORIKO);
}

#[actix_web::test]
async fn puts_on_and_takes_off_a_text_badge() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());

    let on = answer(give_text(&badges, "Steve", hello(), known));
    assert_eq!(on, "`Steve` now wears the text `Hello, \"you\"`.");
    let expected = json!({
        "text": "Hello, \"you\"",
        "colour": "#FF66AA",
        "bold": true,
        "italic": false,
        "underline": false,
        "strikethrough": true
    });
    assert_eq!(shown(&badges), expected);
    assert_eq!(shown(&load(folder.path())), expected);
    assert!(give(&badges, "kachimachi").starts_with("`Steve` already wears the text `Hello"));

    let off = remove(&badges, "text");
    assert_eq!(off, "Removed the text `Hello, \"you\"` from `Steve`.");
    give(&badges, "shioriko");
    assert_eq!(&*load(folder.path()).list(), SHIORIKO);
}

#[actix_web::test]
async fn only_asks_mojang_when_needed() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    give_badge(&badges, SAME_PLAYER_WITHOUT_DASHES, "shioriko", known).unwrap();

    assert!(remove_badge(&badges, PLAYER, "shioriko", unreachable).is_ok());
    let by_name = |search: &Search| {
        assert_eq!(*search, Search::Name("steve".to_owned()));
        Ok(Some(steve()))
    };
    assert!(give_badge(&badges, " steve ", "shioriko", by_name).is_ok());
    assert_eq!(&*badges.list(), SHIORIKO);
}

#[actix_web::test]
async fn refuses_wrong_players_and_badges() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());

    let name = give_badge(&badges, "../steve", "shioriko", known);
    assert_eq!(name, Err(Problem::WrongPlayer));
    let name = remove_badge(&badges, "../steve", "shioriko", known);
    assert_eq!(name, Err(Problem::WrongPlayer));
    for badge in ["", "dyes40", "text", "wear shioriko"] {
        let refused = give_badge(&badges, PLAYER, badge, known);
        assert_eq!(refused, Err(Problem::WrongBadge), "{badge}");
    }
    for badge in ["", "dyes40", "everything"] {
        let refused = remove_badge(&badges, PLAYER, badge, known);
        assert_eq!(refused, Err(Problem::WrongBadge), "{badge}");
    }
    let nobody = give_badge(&badges, PLAYER, "shioriko", unknown);
    assert_eq!(nobody, Err(Problem::UnknownPlayer));
    let offline = give_badge(&badges, PLAYER, "shioriko", unreachable);
    assert_eq!(offline, Err(Problem::NoMojang));
    assert_eq!(&*badges.list(), "{}");
}

#[actix_web::test]
async fn changes_nothing_when_saving_fails() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    give(&badges, "shioriko");
    let swap = offer(give_badge(&badges, "Steve", "kachimachi", known));
    let database = rusqlite::Connection::open(folder.path().join("badges.db")).unwrap();
    database.execute("DROP TABLE players", []).unwrap();

    let removed = remove_badge(&badges, PLAYER, "shioriko", known);
    let other = Player {
        id: Uuid::from_u128(1),
        name: "Alex".to_owned(),
    };
    let given = give_badge(&badges, "Alex", "shioriko", |_| Ok(Some(other)));

    assert_eq!(removed, Err(Problem::NotSaved));
    assert_eq!(given, Err(Problem::NotSaved));
    assert_eq!(edits::replace(&badges, swap), Err(Problem::NotSaved));
    assert_eq!(&*badges.list(), SHIORIKO);
}

#[actix_web::test]
async fn does_not_replace_a_broken_list() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("badges.db");
    fs::write(&file, "broken".repeat(1000)).unwrap();

    assert!(BadgeList::load(&file).is_err());
}

#[actix_web::test]
async fn reads_answers_from_mojang() {
    let answer = format!("{{\"id\":\"{SAME_PLAYER_WITHOUT_DASHES}\",\"name\":\"Steve\"}}");

    assert_eq!(players::read_player(&answer).unwrap(), Some(steve()));
    assert_eq!(players::read_player("").unwrap(), None);
    assert!(players::read_player("{}").is_err());
}

#[actix_web::test]
async fn refuses_text_that_cannot_be_a_name() {
    for text in ["", "two words", "a/b", "a?b", "é", "seventeen_letters"] {
        assert_eq!(players::read_search(text), None, "{text}");
    }
}

#[actix_web::test]
async fn the_public_list_can_only_be_read() {
    let folder = TempDir::new().unwrap();
    let badges = web::Data::new(load(folder.path()));
    give(&badges, "shioriko");
    let app = test::init_service(
        App::new()
            .app_data(badges.clone())
            .configure(visits::routes),
    )
    .await;

    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        let request = test::TestRequest::default()
            .method(method)
            .uri(visits::BADGES_PATH)
            .to_request();
        let status = test::call_service(&app, request).await.status();
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
    let request = test::TestRequest::get().uri(visits::BADGES_PATH).to_request();
    let body = test::call_and_read_body(&app, request).await;
    assert_eq!(body, SHIORIKO);
}

#[actix_web::test]
async fn only_obeys_the_owner_in_their_server() {
    let folder = TempDir::new().unwrap();
    let owner = UserId::new(1);
    let server = GuildId::new(2);
    let bot = Bot {
        owner,
        server,
        badges: web::Data::new(load(folder.path())),
    };

    assert!(bot.allows(owner, Some(server)));
    assert!(!bot.allows(UserId::new(3), Some(server)));
    assert!(!bot.allows(owner, Some(GuildId::new(3))));
    assert!(!bot.allows(owner, None));
}

#[actix_web::test]
async fn cleans_up_text_and_colour() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    for (colour, expected) in [
        ("ff66aa", "#FF66AA"),
        (" #00aAff ", "#00AAFF"),
        ("", "#FFFFFF"),
        ("  ", "#FFFFFF"),
    ] {
        let text = TextBadge {
            text: "  ♡ é 猫 ".to_owned(),
            colour: colour.to_owned(),
            ..TextBadge::default()
        };
        give_text(&badges, "Steve", text, known).unwrap();
        assert_eq!(shown(&badges)["colour"], expected);
        assert_eq!(shown(&badges)["text"], "♡ é 猫");
        remove(&badges, "text");
    }
}

#[actix_web::test]
async fn refuses_wrong_text_and_colours() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    let give = |text: &str, colour: &str| {
        let badge = TextBadge {
            text: text.to_owned(),
            colour: colour.to_owned(),
            ..TextBadge::default()
        };
        give_text(&badges, "Steve", badge, known)
    };

    for text in [
        "",
        "   ",
        "two\nlines",
        "a\tb",
        "§cred",
        "a\u{2028}b",
        "a\u{0}b",
        "a\u{AD}b",
        "\u{200B}",
        "a\u{200D}b",
        "a\u{202E}b",
        "a\u{2066}b",
        "\u{FEFF}a",
        "a\u{E0041}",
        "\u{FE0F}",
        "👨\u{200D}👩",
        &"x".repeat(25),
        &"😺".repeat(13),
    ] {
        assert_eq!(give(text, "#FF66AA"), Err(Problem::WrongText), "{text:?}");
    }
    for colour in ["#", "red", "#FFF", "#FF66AAA", "##FF66A", "#GG66AA", "#ééé"] {
        assert_eq!(give("hi", colour), Err(Problem::WrongColour), "{colour}");
    }
    assert_eq!(&*badges.list(), "{}");
    for longest in ["x".repeat(24), "😺".repeat(12)] {
        assert!(give(&longest, "#FF66AA").is_ok());
        remove(&badges, "text");
    }
}

#[actix_web::test]
async fn drops_the_hidden_mark_of_emojis() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    let hearts = "❤\u{FE0F}".repeat(24);

    for (given, expected) in [
        ("❤\u{FE0F}", "❤"),
        ("☀\u{FE0F} hi 🐱", "☀ hi 🐱"),
        (hearts.as_str(), &"❤".repeat(24)),
    ] {
        let text = TextBadge {
            text: given.to_owned(),
            ..TextBadge::default()
        };
        give_text(&badges, "Steve", text, known).unwrap();
        assert_eq!(shown(&badges)["text"], expected);
        assert_eq!(shown(&badges)["colour"], "#FFFFFF");
        remove(&badges, "text");
    }
}
