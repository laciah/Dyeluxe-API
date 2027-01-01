use std::{fs, io, path::Path};

use actix_web::{
    App,
    dev::ServiceResponse,
    http::{Method, StatusCode},
    test, web,
};
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use serenity::all::{GuildId, UserId};
use tempfile::TempDir;
use uuid::Uuid;

use crate::{
    bot::{self, Bot, Choice},
    edits::{Problem, give_badge, remove_badge},
    owners::BadgeList,
    pictures::{Drawing, MOST_PICTURES},
    players::{Player, Search},
    shrink::{self, LONGEST_SIDE},
    uploads::{self, Refusal, Reply, Upload},
    visits,
};

const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);
const NOTHING: Rgba<u8> = Rgba([0, 0, 0, 0]);
const DATABASE: &str = "badges.db";

fn load(folder: &Path) -> BadgeList {
    BadgeList::load(&folder.join(DATABASE)).unwrap()
}

fn write(picture: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut file = io::Cursor::new(Vec::new());
    picture.write_to(&mut file, format).unwrap();
    file.into_inner()
}

fn png(picture: &RgbaImage) -> Vec<u8> {
    write(picture, ImageFormat::Png)
}

fn square(colour: Rgba<u8>) -> Vec<u8> {
    png(&RgbaImage::from_pixel(80, 80, colour))
}

fn read(png: &[u8]) -> RgbaImage {
    image::load_from_memory(png).unwrap().into_rgba8()
}

fn shrunk(upload: &[u8]) -> RgbaImage {
    read(&shrink::shrink(upload).unwrap().picture.small.png)
}

fn big(upload: &[u8]) -> Option<RgbaImage> {
    let big = shrink::shrink(upload).unwrap().picture.big?;
    let picture = read(&big.png);
    assert_eq!(picture.dimensions(), (big.width, big.height));
    Some(picture)
}

fn large(colour: Rgba<u8>) -> Vec<u8> {
    png(&RgbaImage::from_pixel(200, 200, colour))
}

fn refused(upload: &[u8]) -> Option<Refusal> {
    shrink::shrink(upload).err()
}

fn add(badges: &BadgeList, name: &str, file: Vec<u8>) -> Result<Reply, Refusal> {
    let upload = Upload {
        address: String::new(),
        size: 0,
    };
    uploads::add(badges, name, &upload, |_| Ok(file))
}

fn list(badges: &BadgeList) -> Value {
    serde_json::from_str(&badges.list_pictures()).unwrap()
}

fn find_player(search: &Search) -> io::Result<Option<Player>> {
    let Search::Id(id) = search else {
        return Ok(None);
    };
    Ok(Some(Player {
        id: *id,
        name: format!("Player{}", id.as_u128()),
    }))
}

fn header<'a>(answer: &'a ServiceResponse, name: &str) -> &'a str {
    answer.headers().get(name).unwrap().to_str().unwrap()
}

fn player(number: u128) -> String {
    Uuid::from_u128(number).to_string()
}

fn give(badges: &BadgeList, number: u128, badge: &str) -> Result<String, Problem> {
    give_badge(badges, &player(number), badge, find_player)
}

#[actix_web::test]
async fn trims_and_shrinks_to_forty_tall() {
    let mut picture = RgbaImage::from_pixel(300, 300, NOTHING);
    for x in 100..200 {
        for y in 50..250 {
            picture.put_pixel(x, y, RED);
        }
    }

    let shrunk = shrunk(&png(&picture));

    assert_eq!(shrunk.dimensions(), (20, 40));
    assert!(shrunk.pixels().all(|pixel| *pixel == RED));
    let big = big(&png(&picture)).unwrap();
    assert_eq!(big.dimensions(), (80, 160));
    assert!(big.pixels().all(|pixel| *pixel == RED));
}

#[actix_web::test]
async fn never_blows_a_small_picture_up_to_the_big_size() {
    for (width, height, expected) in [
        (160, 160, Some((160, 160))),
        (159, 159, None),
        (10, 159, None),
        (1, 160, Some((1, 160))),
        (320, 100, Some((320, 160))),
        (319, 100, None),
        (400, 100, Some((320, 160))),
    ] {
        let picture = png(&RgbaImage::from_pixel(width, height, RED));
        let size = big(&picture).map(|big| big.dimensions());
        assert_eq!(size, expected, "{width}x{height}");
    }
}

#[actix_web::test]
async fn the_big_picture_keeps_its_pixels_when_it_already_fits() {
    let picture = RgbaImage::from_fn(200, 160, |x, y| {
        Rgba([x as u8, y as u8, 90, 255 - x as u8])
    });

    assert_eq!(big(&png(&picture)), Some(picture));
}

#[actix_web::test]
async fn keeps_a_picture_that_already_fits() {
    let picture = RgbaImage::from_fn(42, 40, |x, y| {
        Rgba([x as u8 * 6, y as u8 * 6, 90, 255 - x as u8])
    });

    assert_eq!(shrunk(&png(&picture)), picture);
}

#[actix_web::test]
async fn centres_pictures_that_are_too_wide() {
    let shrunk = shrunk(&png(&RgbaImage::from_pixel(400, 100, RED)));

    assert_eq!(shrunk.dimensions(), (80, 40));
    assert_eq!(shrunk.get_pixel(40, 9).0[3], 0);
    assert_eq!(*shrunk.get_pixel(40, 10), RED);
    assert_eq!(*shrunk.get_pixel(40, 29), RED);
    assert_eq!(shrunk.get_pixel(40, 30).0[3], 0);
}

#[actix_web::test]
async fn see_through_pixels_take_the_colour_beside_them() {
    let picture = RgbaImage::from_fn(200, 200, |x, y| {
        let (x, y) = (x as i32 - 100, y as i32 - 100);
        if x * x + y * y < 10_000 { RED } else { NOTHING }
    });

    let picture = png(&picture);

    for size in [shrunk(&picture), big(&picture).unwrap()] {
        assert_eq!(size.get_pixel(0, 0).0[3], 0);
        for pixel in size.pixels() {
            assert_eq!(pixel.0[..3], RED.0[..3]);
        }
    }
}

#[actix_web::test]
async fn survives_the_most_extreme_shapes() {
    for (width, height, expected) in [
        (1, 1, (40, 40)),
        (LONGEST_SIDE, 1, (80, 40)),
        (1, LONGEST_SIDE, (1, 40)),
        (LONGEST_SIDE, LONGEST_SIDE, (40, 40)),
    ] {
        let picture = png(&RgbaImage::from_pixel(width, height, RED));
        assert_eq!(shrunk(&picture).dimensions(), expected);
    }
}

#[actix_web::test]
async fn refuses_files_that_are_not_good_pictures() {
    let good = square(RED);
    let half = &good[..good.len() / 2];
    let too_wide = png(&RgbaImage::from_pixel(LONGEST_SIDE + 1, 1, RED));
    let too_tall = png(&RgbaImage::from_pixel(1, LONGEST_SIDE + 1, RED));
    let mut lying = good.clone();
    lying[16..24].fill(0x7f);

    let uploads: [(&[u8], Refusal); 9] = [
        (b"", Refusal::NotPng),
        (b"<svg></svg>", Refusal::NotPng),
        (b"\xff\xd8\xff\xe0", Refusal::NotPng),
        (b"GIF89a", Refusal::NotPng),
        (&good[..8], Refusal::Broken),
        (half, Refusal::Broken),
        (&too_wide, Refusal::TooLarge),
        (&too_tall, Refusal::TooLarge),
        (&square(NOTHING), Refusal::Empty),
    ];
    for (upload, refusal) in uploads {
        assert_eq!(refused(upload), Some(refusal), "{} bytes", upload.len());
    }
    assert!(refused(&lying).is_some());
}

#[actix_web::test]
async fn never_saves_the_uploaded_file_itself() {
    let mut upload = large(RED);
    upload.extend(b"hidden words");
    let picture = shrink::shrink(&upload).unwrap().picture;

    assert_eq!(picture.drawings().count(), 2);
    for drawing in picture.drawings() {
        assert_ne!(drawing.png, upload);
        assert!(!drawing.png.windows(6).any(|part| part == b"hidden"));
    }
}

#[actix_web::test]
async fn adds_a_picture_and_shows_a_preview() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());

    let reply = add(&badges, " Frog ", square(RED)).unwrap();

    assert_eq!(
        reply.text,
        "Added `frog`, but it's small. Add it again at least 160 pixels tall to make it sharper."
    );
    assert_eq!(read(&reply.preview.unwrap()).dimensions(), (240, 240));
    let file = list(&badges)["frog"]["file"].as_str().unwrap().to_owned();
    let expected = json!({
        "frog": {
            "file": file,
            "width": 40,
            "height": 40
        }
    });
    assert_eq!(list(&badges), expected);
    let png = badges.find_png(&file).unwrap();
    assert_eq!(Drawing::new(png.to_vec(), 40, 40).file, file);
}

#[actix_web::test]
async fn lists_and_shows_both_sizes_of_a_big_picture() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());

    let reply = add(&badges, "frog", large(RED)).unwrap();

    assert_eq!(reply.text, "Added `frog`. Give it to a player with `/badge`.");
    assert_eq!(read(&reply.preview.unwrap()).dimensions(), (160, 160));
    let listed = list(&badges)["frog"].clone();
    let expected = json!({
        "file": listed["file"],
        "width": 40,
        "height": 40,
        "big": {
            "file": listed["big"]["file"],
            "width": 160,
            "height": 160
        }
    });
    assert_eq!(listed, expected);
    for (drawing, side) in [(&listed, 40), (&listed["big"], 160)] {
        let file = drawing["file"].as_str().unwrap();
        let png = badges.find_png(file).unwrap();
        assert_eq!(read(&png).dimensions(), (side, side));
        assert_eq!(Drawing::new(png.to_vec(), side, side).file, file);
    }
}

#[actix_web::test]
async fn a_bigger_picture_makes_a_small_one_sharper() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    for number in 1..MOST_PICTURES {
        add(&badges, &format!("frog{number}"), square(RED)).unwrap();
    }
    add(&badges, "frog", square(RED)).unwrap();
    give(&badges, 1, "frog").unwrap();
    let players = badges.list();
    let small = list(&badges)["frog"]["file"].clone();

    let reply = add(&badges, "frog", large(RED)).unwrap();

    assert_eq!(
        reply.text,
        "`frog` is sharper now. Everyone who wears it keeps it."
    );
    assert_eq!(badges.list(), players);
    assert_eq!(list(&badges)["frog"]["file"], small);
    assert_eq!(list(&badges)["frog"]["big"]["height"], 160);
    assert_eq!(list(&badges).as_object().unwrap().len(), MOST_PICTURES);
    let loaded = load(folder.path());
    assert_eq!(loaded.list(), players);
    assert_eq!(loaded.list_pictures(), badges.list_pictures());
    for again in [square(RED), large(RED)] {
        let refusal = add(&badges, "frog", again).err();
        assert_eq!(refusal, Some(Refusal::TakenName("frog".to_owned())));
    }
}

#[actix_web::test]
async fn opens_a_database_from_before_the_big_pictures() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", square(RED)).unwrap();
    let before = badges.list_pictures();
    let database = rusqlite::Connection::open(folder.path().join(DATABASE)).unwrap();
    database.execute("DROP TABLE big_pictures", []).unwrap();

    assert_eq!(load(folder.path()).list_pictures(), before);
}

#[actix_web::test]
async fn keeps_pictures_and_wearers_after_a_restart_and_a_backup() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", large(RED)).unwrap();
    let given = give(&badges, 1, "frog").unwrap();
    assert_eq!(given, "`Player1` now wears `frog`.");
    let players = format!("{{\"{}\":\"frog\"}}", player(1));
    let backup = TempDir::new().unwrap();
    fs::copy(folder.path().join(DATABASE), backup.path().join(DATABASE)).unwrap();

    for place in [&folder, &backup] {
        let loaded = load(place.path());
        assert_eq!(&*loaded.list(), players);
        assert_eq!(loaded.list_pictures(), badges.list_pictures());
        let frog = &list(&loaded)["frog"];
        for file in [&frog["file"], &frog["big"]["file"]] {
            let png = loaded.find_png(file.as_str().unwrap());
            assert!(png.is_some());
            assert_eq!(png, badges.find_png(file.as_str().unwrap()));
        }
    }
}

#[actix_web::test]
async fn refuses_wrong_and_taken_names() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", square(RED)).unwrap();

    for name in [
        "",
        "two words",
        "a-b",
        "é",
        "../frog",
        "text",
        &"x".repeat(25),
    ] {
        let refusal = add(&badges, name, square(RED)).err();
        assert_eq!(refusal, Some(Refusal::WrongName), "{name}");
    }
    let taken = add(&badges, "FROG", square(RED)).err();
    assert_eq!(taken, Some(Refusal::TakenName("frog".to_owned())));
    assert!(add(&badges, &"x".repeat(24), square(RED)).is_ok());
}

#[actix_web::test]
async fn stops_at_the_most_pictures() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    for number in 0..MOST_PICTURES {
        add(&badges, &format!("frog{number}"), square(RED)).unwrap();
    }

    let refusal = add(&badges, "last", square(RED)).err();
    assert_eq!(refusal, Some(Refusal::Full));
    uploads::delete(&badges, "frog0", find_player).unwrap();
    assert!(add(&badges, "last", square(RED)).is_ok());
}

#[actix_web::test]
async fn only_deletes_pictures_nobody_wears() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", square(RED)).unwrap();
    for number in 1..=7 {
        give(&badges, number, "frog").unwrap();
    }

    let refusal = uploads::delete(&badges, "frog", find_player).unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "`frog` is worn by `Player1`, `Player2`, `Player3`, `Player4`, `Player5`, 2 more. \
        Take it off first with `/remove badge`."
    );
    assert!(list(&badges)["frog"].is_object());

    for number in 1..=7 {
        remove_badge(&badges, &player(number), "frog", find_player).unwrap();
    }
    let reply = uploads::delete(&badges, "frog", find_player).unwrap();
    assert_eq!(reply, Reply::new("Deleted `frog`."));
    assert_eq!(&*badges.list_pictures(), "{}");
    assert_eq!(&*load(folder.path()).list_pictures(), "{}");

    for name in ["frog", "shioriko", "text", ""] {
        let refusal = uploads::delete(&badges, name, find_player).err();
        assert_eq!(refusal, Some(Refusal::UnknownPicture), "{name}");
    }
    assert_eq!(give(&badges, 1, "frog"), Err(Problem::WrongBadge));
}

#[actix_web::test]
async fn a_name_used_again_gets_the_new_picture() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", large(RED)).unwrap();
    let old = list(&badges)["frog"]["file"].as_str().unwrap().to_owned();
    let old_big = list(&badges)["frog"]["big"]["file"].as_str().unwrap().to_owned();
    uploads::delete(&badges, "frog", find_player).unwrap();

    add(&badges, "frog", square(Rgba([0, 255, 0, 255]))).unwrap();

    let new = list(&badges)["frog"]["file"].as_str().unwrap().to_owned();
    assert_ne!(old, new);
    assert_eq!(badges.find_png(&old), None);
    assert_eq!(badges.find_png(&old_big), None);
    assert!(list(&badges)["frog"]["big"].is_null());
    assert_eq!(load(folder.path()).list_pictures(), badges.list_pictures());
    assert!(badges.find_png(&new).is_some());
}

#[actix_web::test]
async fn changes_nothing_when_a_picture_cannot_be_saved() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    add(&badges, "frog", square(RED)).unwrap();
    let before = badges.list_pictures();
    let database = rusqlite::Connection::open(folder.path().join(DATABASE)).unwrap();
    database.execute("DROP TABLE pictures", []).unwrap();

    let added = add(&badges, "toad", square(RED)).err();
    let deleted = uploads::delete(&badges, "frog", find_player).err();

    assert_eq!(added, Some(Refusal::NotSaved));
    assert_eq!(deleted, Some(Refusal::NotSaved));
    assert_eq!(badges.list_pictures(), before);
}

#[actix_web::test]
async fn only_downloads_small_files_from_discord() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    for address in [
        "http://cdn.discordapp.com/attachments/1/2/a.png",
        "https://cdn.discordapp.com.example.com/a.png",
        "https://cdn.discordapp.com@example.com/a.png",
        "https://someone@cdn.discordapp.com/a.png",
        "https://cdn.discordapp.com:444/a.png",
        "https://127.0.0.1/a.png",
        "file:///etc/passwd",
        "",
    ] {
        assert!(!uploads::is_from_discord(address), "{address}");
        let upload = Upload {
            address: address.to_owned(),
            size: 1,
        };
        let refusal = uploads::add(&badges, "frog", &upload, uploads::download).err();
        assert_eq!(refusal, Some(Refusal::NotDownloaded), "{address}");
    }
    let huge = Upload {
        address: "https://cdn.discordapp.com/ephemeral-attachments/1/2/a.png?ex=1".to_owned(),
        size: 9 * 1024 * 1024,
    };
    assert!(uploads::is_from_discord(&huge.address));
    assert_eq!(uploads::download(&huge), Err(Refusal::TooHeavy));
}

#[actix_web::test]
async fn everyone_can_read_pictures_but_not_change_them() {
    let folder = TempDir::new().unwrap();
    let badges = web::Data::new(load(folder.path()));
    add(&badges, "frog", square(RED)).unwrap();
    let file = list(&badges)["frog"]["file"].as_str().unwrap().to_owned();
    let app = test::init_service(
        App::new()
            .app_data(badges.clone())
            .configure(visits::routes),
    )
    .await;
    let send = async |method: Method, address: &str| {
        let request = test::TestRequest::with_uri(address).method(method);
        test::call_service(&app, request.to_request()).await
    };
    let picture = format!("{}/{file}.png", visits::PICTURES_PATH);

    let answer = send(Method::GET, visits::PICTURES_PATH).await;
    assert_eq!(header(&answer, "content-type"), "application/json");
    assert_eq!(test::read_body(answer).await, badges.list_pictures().as_bytes());

    let answer = send(Method::GET, &picture).await;
    assert_eq!(header(&answer, "content-type"), "image/png");
    assert_eq!(header(&answer, "cache-control"), "public, max-age=86400");
    let body = test::read_body(answer).await;
    assert_eq!(Drawing::new(body.to_vec(), 40, 40).file, file);

    for name in ["frog".to_owned(), "0".repeat(64), "..%2fbadges".to_owned()] {
        let address = format!("{}/{name}.png", visits::PICTURES_PATH);
        let answer = send(Method::GET, &address).await;
        assert_eq!(answer.status(), StatusCode::NOT_FOUND, "{name}");
        assert_eq!(header(&answer, "cache-control"), "no-store");
    }
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        for address in [visits::PICTURES_PATH, &picture] {
            let status = send(method.clone(), address).await.status();
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        }
    }
}

#[actix_web::test]
async fn offers_uploaded_pictures_in_discord() {
    let folder = TempDir::new().unwrap();
    let badges = load(folder.path());
    for number in 0..30 {
        add(&badges, &format!("frog{number}"), square(RED)).unwrap();
    }
    add(&badges, "shioriko", square(RED)).unwrap();
    let bot = Bot {
        owner: UserId::new(1),
        server: GuildId::new(2),
        badges: web::Data::new(badges),
    };
    let ids = |command: &str, typed: &str| -> Vec<String> {
        bot::narrow(bot.list_choices(command), typed)
            .into_iter()
            .map(|Choice { id, .. }| id)
            .collect()
    };

    assert_eq!(ids("badge", "").len(), 25);
    assert_eq!(ids("badge", " SHIO "), ["shioriko"]);
    assert_eq!(ids("badge", "frog29"), ["frog29"]);
    assert!(ids("badge", "text").is_empty());
    assert_eq!(ids("remove", "text"), ["text"]);
    assert_eq!(ids("remove", "frog29"), ["frog29"]);
    assert_eq!(ids("picture", "frog29"), ["frog29"]);
    assert_eq!(ids("picture", "shioriko"), ["shioriko"]);

    let choices = bot.list_choices("remove");
    for (given, expected) in [
        ("Shioriko", "shioriko"),
        ("text badge", "text"),
        (" FROG3 ", "frog3"),
        ("toad", "toad"),
    ] {
        assert_eq!(bot::find_choice(&choices, given), expected);
    }
}
