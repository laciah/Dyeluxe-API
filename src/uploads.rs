use std::{
    fmt, io,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use ureq::{
    Agent,
    http::{StatusCode, Uri},
};
use uuid::Uuid;

use crate::{
    edits::Swap,
    owners::{Added, BadgeList, Deleted},
    pictures::{self, BIG, MOST_PICTURES},
    players::{Player, Search},
    shrink::{self, LONGEST_SIDE},
};

const DISCORD_FILES: &str = "cdn.discordapp.com";
const BIGGEST_UPLOAD: u64 = 8 * 1024 * 1024;
const LONGEST_DOWNLOAD: Duration = Duration::from_secs(30);
const MOST_NAMES: usize = 5;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub struct Upload {
    pub address: String,
    pub size: u64,
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    pub preview: Option<Vec<u8>>,
    pub swap: Option<Swap>,
}

impl Reply {
    pub fn new(text: impl Into<String>) -> Reply {
        Reply {
            text: text.into(),
            preview: None,
            swap: None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Refusal {
    WrongName,
    TakenName(String),
    UnknownPicture,
    Worn { picture: String, players: String },
    Full,
    NotPng,
    Broken,
    Empty,
    TooLarge,
    TooHeavy,
    NotDownloaded,
    NotSaved,
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Refusal::WrongName => {
                "The name needs 1 to 24 of a-z, 0-9 and _, and can't be `text`."
            }
            Refusal::UnknownPicture => "There is no uploaded picture with that name.",
            Refusal::NotPng => "That isn't a PNG picture.",
            Refusal::Broken => "That picture is broken.",
            Refusal::Empty => "That picture is fully see-through.",
            Refusal::TooHeavy => "That picture is over 8 MB.",
            Refusal::NotDownloaded => "Could not get the picture from Discord. Try again.",
            Refusal::NotSaved => "Could not save that. Nothing was changed.",
            Refusal::TooLarge => {
                return write!(
                    formatter,
                    "That picture is over {LONGEST_SIDE} pixels wide or tall."
                );
            }
            Refusal::Full => {
                return write!(
                    formatter,
                    "There are already {MOST_PICTURES} pictures. Delete one first."
                );
            }
            Refusal::TakenName(name) => {
                return write!(formatter, "There is already a picture called `{name}`.");
            }
            Refusal::Worn { picture, players } => {
                return write!(
                    formatter,
                    "`{picture}` is worn by {players}. Take it off first with `/remove badge`."
                );
            }
        })
    }
}

pub fn add(
    badges: &BadgeList,
    name: &str,
    upload: &Upload,
    download: impl FnOnce(&Upload) -> Result<Vec<u8>, Refusal>,
) -> Result<Reply, Refusal> {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let name = pictures::read_name(name).ok_or(Refusal::WrongName)?;
    let shrunk = shrink::shrink(&download(upload)?)?;
    let is_small = shrunk.picture.big.is_none();
    let text = match badges.add(&name, shrunk.picture).map_err(explain_unsaved)? {
        Added::Taken => return Err(Refusal::TakenName(name)),
        Added::Full => return Err(Refusal::Full),
        Added::Sharper => format!("`{name}` is sharper now. Everyone who wears it keeps it."),
        Added::Done if is_small => format!(
            "Added `{name}`, but it's small. \
            Add it again at least {BIG} pixels tall to make it sharper."
        ),
        Added::Done => format!("Added `{name}`. Give it to a player with `/badge`."),
    };
    Ok(Reply {
        preview: Some(shrunk.preview),
        ..Reply::new(text)
    })
}

pub fn delete(
    badges: &BadgeList,
    name: &str,
    find_player: impl Fn(&Search) -> io::Result<Option<Player>>,
) -> Result<Reply, Refusal> {
    match badges.delete(name).map_err(explain_unsaved)? {
        Deleted::Done => Ok(Reply::new(format!("Deleted `{name}`."))),
        Deleted::Unknown => Err(Refusal::UnknownPicture),
        Deleted::Worn(players) => Err(Refusal::Worn {
            picture: name.to_owned(),
            players: write_names(&players, find_player),
        }),
    }
}

fn write_names(
    players: &[Uuid],
    find_player: impl Fn(&Search) -> io::Result<Option<Player>>,
) -> String {
    let mut names: Vec<_> = players
        .iter()
        .take(MOST_NAMES)
        .map(|&id| match find_player(&Search::Id(id)) {
            Ok(Some(player)) => format!("`{}`", player.name),
            _ => format!("`{id}`"),
        })
        .collect();
    if players.len() > MOST_NAMES {
        names.push(format!("{} more", players.len() - MOST_NAMES));
    }
    names.join(", ")
}

pub fn download(upload: &Upload) -> Result<Vec<u8>, Refusal> {
    if !is_from_discord(&upload.address) {
        return Err(Refusal::NotDownloaded);
    }
    if upload.size > BIGGEST_UPLOAD {
        return Err(Refusal::TooHeavy);
    }
    fetch(&upload.address).map_err(|error| {
        eprintln!("Could not download a picture: {error}");
        Refusal::NotDownloaded
    })
}

pub fn is_from_discord(address: &str) -> bool {
    address.parse::<Uri>().is_ok_and(|address| {
        address.scheme_str() == Some("https")
            && address
                .authority()
                .is_some_and(|host| host.as_str() == DISCORD_FILES)
    })
}

fn fetch(address: &str) -> io::Result<Vec<u8>> {
    let mut answer = Agent::config_builder()
        .timeout_global(Some(LONGEST_DOWNLOAD))
        .https_only(true)
        .max_redirects(0)
        .build()
        .new_agent()
        .get(address)
        .call()
        .map_err(io::Error::other)?;
    if answer.status() != StatusCode::OK {
        return Err(io::Error::other(format!("Discord said {}", answer.status())));
    }
    answer
        .body_mut()
        .with_config()
        .limit(BIGGEST_UPLOAD)
        .read_to_vec()
        .map_err(io::Error::other)
}

fn explain_unsaved(error: io::Error) -> Refusal {
    eprintln!("Could not save the pictures: {error}");
    Refusal::NotSaved
}
