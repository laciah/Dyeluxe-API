use serde::{Deserialize, Serialize};

pub const TEXT: &str = "text";

const LONGEST_TEXT: usize = 24;
const COLOUR_DIGITS: usize = 6;
const WHITE: &str = "#FFFFFF";

const UNSEEN: &[(char, char)] = &[
    ('\u{AD}', '\u{AD}'),
    ('\u{600}', '\u{605}'),
    ('\u{61C}', '\u{61C}'),
    ('\u{6DD}', '\u{6DD}'),
    ('\u{70F}', '\u{70F}'),
    ('\u{890}', '\u{891}'),
    ('\u{8E2}', '\u{8E2}'),
    ('\u{180E}', '\u{180E}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{2028}', '\u{202E}'),
    ('\u{2060}', '\u{206F}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFF9}', '\u{FFFB}'),
    ('\u{110BD}', '\u{110BD}'),
    ('\u{110CD}', '\u{110CD}'),
    ('\u{13430}', '\u{1343F}'),
    ('\u{1BCA0}', '\u{1BCA3}'),
    ('\u{1D173}', '\u{1D17A}'),
    ('\u{E0000}', '\u{E007F}'),
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct TextBadge {
    pub text: String,
    #[serde(default)]
    pub colour: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub strikethrough: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Worn {
    Picture(String),
    Text(TextBadge),
}

impl Worn {
    pub fn id(&self) -> &str {
        match self {
            Worn::Picture(name) => name,
            Worn::Text(_) => TEXT,
        }
    }

    pub fn name(&self) -> String {
        match self {
            Worn::Picture(name) => format!("`{name}`"),
            Worn::Text(badge) => format!("the text `{}`", badge.text),
        }
    }
}

pub fn read_text(text: &str) -> Option<String> {
    let text = text.replace(is_emoji_mark, "");
    let text = text.trim();
    let length = text.encode_utf16().count();
    let is_allowed = (1..=LONGEST_TEXT).contains(&length)
        && !text
            .chars()
            .any(|letter| letter.is_control() || is_refused(letter));
    is_allowed.then(|| text.to_owned())
}

fn is_emoji_mark(letter: char) -> bool {
    ('\u{FE00}'..='\u{FE0F}').contains(&letter)
}

fn is_refused(letter: char) -> bool {
    letter == '\u{A7}'
        || UNSEEN
            .iter()
            .any(|&(first, last)| (first..=last).contains(&letter))
}

pub fn read_colour(colour: &str) -> Option<String> {
    let colour = colour.trim();
    if colour.is_empty() {
        return Some(WHITE.to_owned());
    }
    let digits = colour.strip_prefix('#').unwrap_or(colour);
    let is_allowed = digits.len() == COLOUR_DIGITS
        && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_allowed.then(|| format!("#{}", digits.to_ascii_uppercase()))
}
