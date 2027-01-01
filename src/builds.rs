use std::{
    fs::{self, File},
    io::{self, Read},
};

use actix_multipart::form::{MultipartForm, MultipartFormConfig, tempfile::TempFile, text::Text};
use actix_web::{
    Error, HttpResponse,
    body::MessageBody,
    dev::{ServiceRequest, ServiceResponse},
    error::{ErrorUnauthorized, InternalError},
    http::StatusCode,
    middleware::{Next, from_fn},
    web,
};
use serde_json::{Value, json};

use crate::{dyes, settings::Settings, util};

pub const UPLOAD_PATH: &str = "/v1/builds";
pub const KEY_HEADER: &str = "dyeluxe-key";

const REPOSITORY: &str = "https://github.com/laciah/Dyeluxe";
const FILE_START: &str = "dyeluxe-";
const JAR_START: [u8; 4] = *b"PK\x03\x04";
const BIGGEST_UPLOAD: usize = 11 * 1024 * 1024;
const FULL_HASH_LENGTH: usize = 40;
const SHORT_HASH_LENGTH: usize = 8;
const LONGEST_VERSION: usize = 40;
const LONGEST_BRANCH: usize = 100;
const LONGEST_MESSAGE: usize = 1000;
const MAIN_BRANCH: &str = "main";
const BULLETS: [&str; 3] = ["- ", "* ", "+ "];

const USES_COMPONENTS: u32 = 1 << 15;
const BUTTON: u8 = 2;
const LINK_BUTTON: u8 = 5;
const SECTION: u8 = 9;
const TEXT: u8 = 10;
const SEPARATOR: u8 = 14;
const CONTAINER: u8 = 17;

type Problem = (StatusCode, &'static str);

#[derive(Debug, MultipartForm)]
pub struct BuildForm {
    #[multipart(limit = "10MB")]
    file: TempFile,
    hash: Text<String>,
    version: Text<String>,
    branch: Text<String>,
    message: Text<String>,
}

pub fn routes(config: &mut web::ServiceConfig) {
    config.service(
        web::resource(UPLOAD_PATH)
            .app_data(MultipartFormConfig::default().total_limit(BIGGEST_UPLOAD))
            .wrap(from_fn(check_key))
            .route(web::post().to(upload)),
    );
}

async fn check_key(
    request: ServiceRequest,
    next: Next<impl MessageBody>,
) -> Result<ServiceResponse<impl MessageBody>, Error> {
    let given = request
        .headers()
        .get(KEY_HEADER)
        .and_then(|header| header.to_str().ok())
        .unwrap_or_default();
    let is_allowed = request
        .app_data::<web::Data<Settings>>()
        .is_some_and(|settings| util::is_same_secret(given, &settings.key));
    if !is_allowed {
        return Err(ErrorUnauthorized("wrong key"));
    }
    next.call(request).await
}

async fn upload(
    form: MultipartForm<BuildForm>,
    settings: web::Data<Settings>,
) -> Result<HttpResponse, Error> {
    let form = form.into_inner();
    match web::block(move || publish(&form, &settings)).await? {
        Ok(link) => Ok(HttpResponse::Ok().json(json!({ "link": link }))),
        Err((status, reason)) => Err(InternalError::new(reason, status).into()),
    }
}

fn publish(form: &BuildForm, settings: &Settings) -> Result<String, Problem> {
    if !is_hash(&form.hash) || !is_version(&form.version) {
        return Err((StatusCode::BAD_REQUEST, "wrong hash or version"));
    }
    if !is_jar(&form.file) {
        return Err((StatusCode::BAD_REQUEST, "not a jar"));
    }
    let short_hash = &form.hash[..SHORT_HASH_LENGTH];
    let file_name = format!("{FILE_START}{}-{short_hash}.jar", *form.version);
    if let Err(error) = save(&form.file, settings, &file_name) {
        eprintln!("Could not save {file_name}: {error}");
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "could not save the jar"));
    }
    let link = format!("{}/{file_name}", settings.downloads);
    if let Err(error) = post_to_discord(form, settings, &link) {
        eprintln!("Could not post {file_name} to Discord: {error}");
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "saved the jar, but could not post it to Discord",
        ));
    }
    println!("Published {file_name}");
    Ok(link)
}

fn is_hash(hash: &str) -> bool {
    hash.len() == FULL_HASH_LENGTH && hash.bytes().all(|letter| letter.is_ascii_hexdigit())
}

fn is_version(version: &str) -> bool {
    (1..=LONGEST_VERSION).contains(&version.len())
        && version
            .bytes()
            .all(|letter| letter.is_ascii_alphanumeric() || b".+-_".contains(&letter))
}

fn is_jar(upload: &TempFile) -> bool {
    let mut start = [0; JAR_START.len()];
    upload
        .file
        .reopen()
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok()
        && start == JAR_START
}

fn save(upload: &TempFile, settings: &Settings, file_name: &str) -> io::Result<()> {
    let unfinished = settings.folder.join(format!("{file_name}.part"));
    io::copy(&mut upload.file.reopen()?, &mut File::create(&unfinished)?)?;
    fs::rename(unfinished, settings.folder.join(file_name))
}

fn shorten(text: &str, longest: usize) -> String {
    text.trim().replace('`', "'").chars().take(longest).collect()
}

fn get_mod_version(upload: &TempFile) -> Option<&str> {
    let name = upload.file_name.as_deref()?;
    let version = name.strip_prefix(FILE_START)?.strip_suffix(".jar")?;
    let version = version.split('+').next()?;
    is_version(version).then_some(version)
}

fn remove_bullet(line: &str) -> &str {
    let line = line.trim();
    BULLETS
        .iter()
        .find_map(|bullet| line.strip_prefix(bullet))
        .unwrap_or(line)
        .trim()
}

fn list_changes(message: &str) -> String {
    shorten(message, LONGEST_MESSAGE)
        .lines()
        .flat_map(|line| line.split(" + "))
        .map(remove_bullet)
        .filter(|change| !change.is_empty())
        .map(|change| format!("+ {change}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn create_post(form: &BuildForm, link: &str) -> Value {
    let title = get_mod_version(&form.file)
        .map_or_else(|| "Dyeluxe".to_owned(), |version| format!("Dyeluxe {version}"));
    let branch = shorten(&form.branch, LONGEST_BRANCH);
    let branch_note = if branch == MAIN_BRANCH {
        String::new()
    } else {
        format!(" • `{branch}`")
    };
    let heading = format!(
        "## {title}\n-# Beta for Minecraft {}{branch_note}",
        *form.version
    );
    let dye = dyes::pick(&form.hash);
    let footer = format!(
        "-# {} • [{}]({REPOSITORY}/commit/{})",
        dye.name,
        &form.hash[..SHORT_HASH_LENGTH],
        *form.hash
    );
    json!({
        "flags": USES_COMPONENTS,
        "allowed_mentions": { "parse": [] },
        "components": [{
            "type": CONTAINER,
            "accent_color": dye.color,
            "components": [
                {
                    "type": SECTION,
                    "components": [create_text(&heading)],
                    "accessory": {
                        "type": BUTTON,
                        "style": LINK_BUTTON,
                        "label": "Download",
                        "url": link,
                    },
                },
                create_text(&format!("```diff\n{}\n```", list_changes(&form.message))),
                { "type": SEPARATOR },
                create_text(&footer),
            ],
        }],
    })
}

fn create_text(content: &str) -> Value {
    json!({ "type": TEXT, "content": content })
}

fn post_to_discord(form: &BuildForm, settings: &Settings, link: &str) -> Result<(), ureq::Error> {
    util::get_http_agent()
        .post(&settings.webhook)
        .query("with_components", "true")
        .query("wait", "true")
        .header("Content-Type", "application/json")
        .send(create_post(form, link).to_string())?;
    Ok(())
}

pub fn cleanup(settings: &Settings) {
    let Ok(folder) = fs::read_dir(&settings.folder) else {
        return;
    };
    for file in folder.flatten() {
        let is_build = file.file_name().to_string_lossy().starts_with(FILE_START);
        let is_old = file
            .metadata()
            .and_then(|details| details.modified())
            .ok()
            .and_then(|saved| saved.elapsed().ok())
            .is_some_and(|age| age >= settings.keep);
        if is_build && is_old {
            let _ = fs::remove_file(file.path());
        }
    }
}
