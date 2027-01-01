use std::{
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    net::IpAddr,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use argon2::{
    ARGON2ID_IDENT, Argon2, Block, Params, PasswordHash, Version, password_hash::phc::Output,
};

use crate::util;

pub const BLOCK_TIME: Duration = Duration::from_secs(60 * 60);
pub const MOST_WRONG: u8 = 5;
pub const MOST_VISITORS: usize = 50_000;

const NETWORK_BITS: u32 = 48;
const HASH_LENGTH: usize = 32;

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Right,
    Wrong,
    Blocked,
}

struct Guesses {
    wrong: u8,
    last: Instant,
}

pub struct Password {
    hash: PasswordHash,
    scrambler: RandomState,
    guesses: Mutex<HashMap<u64, Guesses>>,
    memory: Mutex<Vec<Block>>,
}

impl Password {
    pub fn new(hash: PasswordHash) -> Password {
        Password {
            hash,
            scrambler: RandomState::new(),
            guesses: Mutex::default(),
            memory: Mutex::default(),
        }
    }

    pub fn check(&self, given: &str, address: IpAddr, now: Instant) -> Verdict {
        let network = util::find_network(address, NETWORK_BITS);
        let visitor = self.scrambler.hash_one(network);
        let mut guesses = self.guesses();
        let wrong = guesses
            .get(&visitor)
            .filter(|guesses| is_recent(guesses, now))
            .map_or(0, |guesses| guesses.wrong);
        let is_full = guesses.len() >= MOST_VISITORS && !guesses.contains_key(&visitor);
        if wrong >= MOST_WRONG || is_full {
            return Verdict::Blocked;
        }
        if self.scramble(given).is_some_and(|hash| Some(hash) == self.hash.hash) {
            guesses.remove(&visitor);
            return Verdict::Right;
        }
        let wrong = wrong + 1;
        guesses.insert(visitor, Guesses { wrong, last: now });
        if wrong == MOST_WRONG {
            eprintln!("Blocked someone for an hour after {MOST_WRONG} wrong passwords");
        }
        Verdict::Wrong
    }

    fn scramble(&self, given: &str) -> Option<Output> {
        let params = Params::try_from(&self.hash).ok()?;
        let salt = self.hash.salt?;
        let mut memory = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        memory.resize(params.block_count(), Block::new());
        let mut hash = [0; HASH_LENGTH];
        Argon2::from(params)
            .hash_password_into_with_memory(given.as_bytes(), &salt, &mut hash, &mut memory[..])
            .ok()?;
        Output::new(&hash).ok()
    }

    pub fn forget_old(&self, now: Instant) {
        self.guesses().retain(|_, guesses| is_recent(guesses, now));
    }

    fn guesses(&self) -> MutexGuard<'_, HashMap<u64, Guesses>> {
        self.guesses.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_recent(guesses: &Guesses, now: Instant) -> bool {
    now.saturating_duration_since(guesses.last) < BLOCK_TIME
}

pub fn read_hash(text: &str) -> Option<PasswordHash> {
    let hash = PasswordHash::new(text).ok()?;
    let is_whole = hash.algorithm == ARGON2ID_IDENT
        && hash.version == Some(Version::V0x13.into())
        && hash.hash?.len() == HASH_LENGTH
        && Params::try_from(&hash).is_ok();
    is_whole.then_some(hash)
}
