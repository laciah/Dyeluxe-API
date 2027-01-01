use std::{fmt, io, time::Instant};

use actix_web::{
    Error, HttpRequest, HttpResponse,
    body::MessageBody,
    dev::{ServiceRequest, ServiceResponse},
    error::{ErrorBadRequest, ErrorTooManyRequests, ErrorUnauthorized},
    http::StatusCode,
    middleware::{Next, from_fn},
    web,
};
use serde::Deserialize;

use crate::{
    badges::{self, TEXT, TextBadge, Worn},
    owners::{BadgeList, Given},
    password::{Password, Verdict},
    players::{self, Player, Search},
    util,
};

pub const EDIT_PATH: &str = "/v2/badges/edit";
pub const PASSWORD_HEADER: &str = "dyeluxe-password";

const BIGGEST_REQUEST: usize = 1024;

#[derive(Deserialize)]
#[serde(untagged)]
enum Edit {
    Badge {
        player: String,
        badge: String,
    },
    Remove {
        player: String,
        remove: String,
    },
    Text {
        player: String,
        #[serde(flatten)]
        text: TextBadge,
    },
}

#[derive(Debug, PartialEq)]
pub struct Swap {
    pub player: Player,
    pub old: Worn,
    pub new: Worn,
}

impl Swap {
    pub fn ask(&self) -> String {
        format!(
            "`{}` already wears {}. Replace it with {}?",
            self.player.name,
            self.old.name(),
            self.new.name()
        )
    }
}

impl fmt::Display for Swap {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(
            formatter,
            "`{}` already wears {}. Nothing was changed.",
            self.player.name,
            self.old.name()
        )
    }
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    WrongPlayer,
    WrongBadge,
    WrongText,
    WrongColour,
    UnknownPlayer,
    AlreadyWears(Box<Swap>),
    WearsOther { player: String, worn: String },
    WearsNothing { player: String },
    NoMojang,
    NotSaved,
}

impl Problem {
    fn status(&self) -> StatusCode {
        match self {
            Problem::WrongPlayer
            | Problem::WrongBadge
            | Problem::WrongText
            | Problem::WrongColour => StatusCode::BAD_REQUEST,
            Problem::UnknownPlayer => StatusCode::NOT_FOUND,
            Problem::AlreadyWears(_)
            | Problem::WearsOther { .. }
            | Problem::WearsNothing { .. } => StatusCode::CONFLICT,
            Problem::NoMojang => StatusCode::SERVICE_UNAVAILABLE,
            Problem::NotSaved => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Problem::WrongPlayer => "That isn't a Minecraft name or UUID.",
            Problem::WrongBadge => "There is no badge with that name.",
            Problem::WrongText => {
                "The text needs 1 to 24 characters, without line breaks, § or invisible letters."
            }
            Problem::WrongColour => "The colour has to look like #FF66AA.",
            Problem::UnknownPlayer => "No Minecraft account has that name or UUID.",
            Problem::NoMojang => "Could not reach Mojang. Try again in a minute.",
            Problem::NotSaved => "Could not save that. Nothing was changed.",
            Problem::AlreadyWears(swap) => return write!(formatter, "{swap}"),
            Problem::WearsOther { player, worn } => {
                return write!(formatter, "`{player}` wears {worn}. Nothing was changed.");
            }
            Problem::WearsNothing { player } => {
                return write!(formatter, "`{player}` has no badge.");
            }
        })
    }
}

pub fn routes(config: &mut web::ServiceConfig) {
    config.service(
        web::resource(EDIT_PATH)
            .app_data(web::JsonConfig::default().limit(BIGGEST_REQUEST))
            .wrap(from_fn(check_password))
            .route(web::post().to(edit)),
    );
}

async fn check_password(
    request: ServiceRequest,
    next: Next<impl MessageBody>,
) -> Result<ServiceResponse<impl MessageBody>, Error> {
    let verdict = judge(request.request()).await;
    match verdict {
        Some(Verdict::Right) => next.call(request).await,
        Some(Verdict::Wrong) => Err(ErrorUnauthorized("wrong password")),
        Some(Verdict::Blocked) => Err(ErrorTooManyRequests("too many wrong passwords")),
        None => Err(ErrorBadRequest("no address")),
    }
}

async fn judge(request: &HttpRequest) -> Option<Verdict> {
    let password = request.app_data::<web::Data<Password>>()?.clone();
    let address = util::get_visitor(request)?;
    let given = request
        .headers()
        .get(PASSWORD_HEADER)
        .and_then(|header| header.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let verdict = web::block(move || password.check(&given, address, Instant::now())).await;
    Some(verdict.unwrap_or(Verdict::Blocked))
}

async fn edit(
    edit: web::Json<Edit>,
    badges: web::Data<BadgeList>,
) -> Result<HttpResponse, Error> {
    let result = web::block(move || match edit.into_inner() {
        Edit::Badge { player, badge } => give_badge(&badges, &player, &badge, players::find),
        Edit::Remove { player, remove } => remove_badge(&badges, &player, &remove, players::find),
        Edit::Text { player, text } => give_text(&badges, &player, text, players::find),
    })
    .await?;
    Ok(match result {
        Ok(reply) => {
            println!("Edited from the web: {reply}");
            HttpResponse::Ok().body(reply)
        }
        Err(problem) => HttpResponse::build(problem.status()).body(problem.to_string()),
    })
}

pub fn give_badge(
    badges: &BadgeList,
    player: &str,
    id: &str,
    find_player: impl FnOnce(&Search) -> io::Result<Option<Player>>,
) -> Result<String, Problem> {
    let badge = badges.find(id).ok_or(Problem::WrongBadge)?;
    give(badges, player, badge, find_player)
}

pub fn give_text(
    badges: &BadgeList,
    player: &str,
    given: TextBadge,
    find_player: impl FnOnce(&Search) -> io::Result<Option<Player>>,
) -> Result<String, Problem> {
    let text = TextBadge {
        text: badges::read_text(&given.text).ok_or(Problem::WrongText)?,
        colour: badges::read_colour(&given.colour).ok_or(Problem::WrongColour)?,
        ..given
    };
    give(badges, player, Worn::Text(text), find_player)
}

fn give(
    badges: &BadgeList,
    player: &str,
    badge: Worn,
    find_player: impl FnOnce(&Search) -> io::Result<Option<Player>>,
) -> Result<String, Problem> {
    let search = players::read_search(player).ok_or(Problem::WrongPlayer)?;
    let player = look_up(&search, find_player)?;
    match badges
        .give(player.id, badge.clone())
        .map_err(explain_unsaved)?
    {
        Given::Done => Ok(format!("`{}` now wears {}.", player.name, badge.name())),
        Given::Wears(old) => Err(refuse(player, old, badge)),
        Given::Gone => Err(Problem::WrongBadge),
    }
}

pub fn replace(badges: &BadgeList, swap: Swap) -> Result<String, Problem> {
    let Swap { player, old, new } = swap;
    match badges
        .replace(player.id, &old, new.clone())
        .map_err(explain_unsaved)?
    {
        Given::Done => Ok(format!(
            "`{}` now wears {} instead of {}.",
            player.name,
            new.name(),
            old.name()
        )),
        Given::Wears(other) => Err(refuse(player, other, new)),
        Given::Gone => Err(Problem::WrongBadge),
    }
}

fn refuse(player: Player, old: Worn, new: Worn) -> Problem {
    Problem::AlreadyWears(Box::new(Swap { player, old, new }))
}

pub fn remove_badge(
    badges: &BadgeList,
    player: &str,
    id: &str,
    find_player: impl FnOnce(&Search) -> io::Result<Option<Player>>,
) -> Result<String, Problem> {
    if id != TEXT && badges.find(id).is_none() {
        return Err(Problem::WrongBadge);
    }
    let player = match players::read_search(player).ok_or(Problem::WrongPlayer)? {
        Search::Id(id) => Player {
            id,
            name: id.to_string(),
        },
        search => look_up(&search, find_player)?,
    };
    match badges.remove(player.id, id).map_err(explain_unsaved)? {
        Some(worn) if worn.id() == id => {
            Ok(format!("Removed {} from `{}`.", worn.name(), player.name))
        }
        Some(worn) => Err(Problem::WearsOther {
            player: player.name,
            worn: worn.name(),
        }),
        None => Err(Problem::WearsNothing {
            player: player.name,
        }),
    }
}

fn look_up(
    search: &Search,
    find_player: impl FnOnce(&Search) -> io::Result<Option<Player>>,
) -> Result<Player, Problem> {
    find_player(search)
        .map_err(|error| {
            eprintln!("Could not look up a player: {error}");
            Problem::NoMojang
        })?
        .ok_or(Problem::UnknownPlayer)
}

fn explain_unsaved(error: io::Error) -> Problem {
    eprintln!("Could not save the badges: {error}");
    Problem::NotSaved
}
