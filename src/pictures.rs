use std::iter;

use actix_web::web::Bytes;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::badges::TEXT;

pub const SMALL: u32 = 40;
pub const BIG: u32 = 160;
pub const MOST_PICTURES: usize = 50;

const LONGEST_NAME: usize = 24;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Drawing {
    pub file: String,
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub png: Bytes,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Picture {
    #[serde(flatten)]
    pub small: Drawing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub big: Option<Drawing>,
}

impl Picture {
    pub fn drawings(&self) -> impl Iterator<Item = &Drawing> {
        iter::once(&self.small).chain(&self.big)
    }
}

impl Drawing {
    pub fn new(png: Vec<u8>, width: u32, height: u32) -> Drawing {
        Drawing {
            file: write_hash(&png),
            width,
            height,
            png: png.into(),
        }
    }
}

fn write_hash(png: &[u8]) -> String {
    Sha256::digest(png)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn read_name(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let is_allowed = (1..=LONGEST_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|letter| matches!(letter, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        && name != TEXT;
    is_allowed.then_some(name)
}
