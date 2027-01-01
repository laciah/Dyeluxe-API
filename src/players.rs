use std::io;

use serde_json::Value;
use ureq::Error;
use uuid::Uuid;

use crate::util;

const PROFILES: &str = "https://sessionserver.mojang.com/session/minecraft/profile";
const NAMES: &str = "https://api.minecraftservices.com/minecraft/profile/lookup/name";
const LONGEST_NAME: usize = 16;
const NOT_FOUND: u16 = 404;

#[derive(Debug, PartialEq)]
pub enum Search {
    Id(Uuid),
    Name(String),
}

#[derive(Debug, PartialEq)]
pub struct Player {
    pub id: Uuid,
    pub name: String,
}

pub fn read_search(text: &str) -> Option<Search> {
    let text = text.trim();
    if let Ok(id) = Uuid::parse_str(text) {
        return Some(Search::Id(id));
    }
    is_name(text).then(|| Search::Name(text.to_owned()))
}

fn is_name(text: &str) -> bool {
    (1..=LONGEST_NAME).contains(&text.len())
        && text
            .bytes()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == b'_')
}

pub fn find(search: &Search) -> io::Result<Option<Player>> {
    let address = match search {
        Search::Id(id) => format!("{PROFILES}/{}", id.simple()),
        Search::Name(name) => format!("{NAMES}/{name}"),
    };
    let mut answer = match util::get_http_agent().get(address).call() {
        Ok(answer) => answer,
        Err(Error::StatusCode(NOT_FOUND)) => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
    };
    let profile = answer
        .body_mut()
        .read_to_string()
        .map_err(io::Error::other)?;
    read_player(&profile)
}

pub fn read_player(profile: &str) -> io::Result<Option<Player>> {
    if profile.is_empty() {
        return Ok(None);
    }
    let profile: Value = serde_json::from_str(profile)?;
    let id = profile["id"]
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok());
    let name = profile["name"].as_str();
    match (id, name) {
        (Some(id), Some(name)) => Ok(Some(Player {
            id,
            name: name.to_owned(),
        })),
        _ => Err(io::Error::other("the answer has no id or name")),
    }
}
