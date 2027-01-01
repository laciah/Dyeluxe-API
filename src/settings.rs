use std::{env, num::NonZeroU64, path::PathBuf, time::Duration};

use argon2::PasswordHash;

use crate::password;

const DEFAULT_PORT: u16 = 4270;
const DEFAULT_KEEP_DAYS: u64 = 14;
const SHORTEST_KEY: usize = 32;
const SECONDS_IN_DAY: u64 = 24 * 60 * 60;

pub struct Settings {
    pub port: u16,
    pub key: String,
    pub password: PasswordHash,
    pub folder: PathBuf,
    pub downloads: String,
    pub webhook: String,
    pub keep: Duration,
    pub badges: PathBuf,
    pub bot: Option<BotSettings>,
}

#[derive(Clone)]
pub struct BotSettings {
    pub token: String,
    pub owner: NonZeroU64,
    pub server: NonZeroU64,
}

impl Settings {
    pub fn load() -> Result<Settings, String> {
        let key = needed("DYELUXE_API_KEY")?;
        if key.len() < SHORTEST_KEY {
            return Err(format!(
                "DYELUXE_API_KEY needs at least {SHORTEST_KEY} characters"
            ));
        }
        let password = password::read_hash(&needed("DYELUXE_API_PASSWORD_HASH")?)
            .ok_or("DYELUXE_API_PASSWORD_HASH is not an argon2id hash")?;
        let downloads = needed("DYELUXE_API_DOWNLOADS")?;
        Ok(Settings {
            port: number("DYELUXE_API_PORT", DEFAULT_PORT)?,
            key,
            password,
            folder: PathBuf::from(needed("DYELUXE_API_FOLDER")?),
            downloads: downloads.trim_end_matches('/').to_owned(),
            webhook: needed("DYELUXE_API_WEBHOOK")?,
            keep: days(number("DYELUXE_API_KEEP_DAYS", DEFAULT_KEEP_DAYS)?),
            badges: PathBuf::from(needed("DYELUXE_API_BADGES")?),
            bot: BotSettings::load()?,
        })
    }
}

impl BotSettings {
    fn load() -> Result<Option<BotSettings>, String> {
        let Ok(token) = needed("DYELUXE_BOT_TOKEN") else {
            return Ok(None);
        };
        Ok(Some(BotSettings {
            token,
            owner: id("DYELUXE_BOT_OWNER")?,
            server: id("DYELUXE_BOT_SERVER")?,
        }))
    }
}

pub fn days(amount: u64) -> Duration {
    Duration::from_secs(amount * SECONDS_IN_DAY)
}

fn needed(name: &str) -> Result<String, String> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{name} is missing"))
}

fn id(name: &str) -> Result<NonZeroU64, String> {
    needed(name)?
        .parse()
        .map_err(|_| format!("{name} is not a valid Discord ID"))
}

fn number<Number: std::str::FromStr>(name: &str, default: Number) -> Result<Number, String> {
    match env::var(name) {
        Ok(value) => value
            .parse()
            .map_err(|_| format!("{name} is not a valid number")),
        Err(_) => Ok(default),
    }
}
