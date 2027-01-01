use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
};

use rusqlite::{Connection, Row, params};
use uuid::Uuid;

use crate::{
    badges::{TextBadge, Worn},
    pictures::{BIG, Drawing, Picture, SMALL},
};

const CREATE: &str = "
CREATE TABLE IF NOT EXISTS players (
    player BLOB PRIMARY KEY,
    badges TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS texts (
    player BLOB PRIMARY KEY,
    text TEXT NOT NULL,
    colour TEXT NOT NULL,
    bold INTEGER NOT NULL,
    italic INTEGER NOT NULL,
    underline INTEGER NOT NULL,
    strikethrough INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pictures (
    name TEXT PRIMARY KEY,
    width INTEGER NOT NULL,
    png BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS big_pictures (
    name TEXT PRIMARY KEY,
    width INTEGER NOT NULL,
    png BLOB NOT NULL
) STRICT;";
const LOAD: &str = "
SELECT players.player, badges, text, colour, bold, italic, underline, strikethrough
FROM players LEFT JOIN texts ON texts.player = players.player AND badges = 'text'";
const SAVE_BADGE: &str = "INSERT INTO players VALUES (?1, ?2)";
const SAVE_TEXT: &str = "INSERT INTO texts VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
const DELETE_BADGE: &str = "DELETE FROM players WHERE player = ?1";
const DELETE_TEXT: &str = "DELETE FROM texts WHERE player = ?1";
const LOAD_PICTURES: &str = "
SELECT pictures.name, pictures.width, pictures.png, big_pictures.width, big_pictures.png
FROM pictures LEFT JOIN big_pictures ON big_pictures.name = pictures.name";
const SAVE_PICTURE: &str = "INSERT INTO pictures VALUES (?1, ?2, ?3)";
const SAVE_BIG_PICTURE: &str = "INSERT INTO big_pictures VALUES (?1, ?2, ?3)";
const DELETE_PICTURE: &str = "DELETE FROM pictures WHERE name = ?1";
const DELETE_BIG_PICTURE: &str = "DELETE FROM big_pictures WHERE name = ?1";

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(file: &Path) -> io::Result<Database> {
        let connection = Connection::open(file).map_err(io::Error::other)?;
        connection.execute_batch(CREATE).map_err(io::Error::other)?;
        Ok(Database { connection })
    }

    pub fn load_pictures(&self) -> io::Result<BTreeMap<String, Picture>> {
        self.read_pictures().map_err(io::Error::other)
    }

    pub fn load_players(
        &self,
        pictures: &BTreeMap<String, Picture>,
    ) -> io::Result<HashMap<Uuid, Worn>> {
        self.read_players(pictures).map_err(io::Error::other)
    }

    pub fn save_picture(&mut self, name: &str, picture: &Picture) -> io::Result<()> {
        self.write_picture(name, Some(picture))
            .map_err(io::Error::other)
    }

    pub fn delete_picture(&mut self, name: &str) -> io::Result<()> {
        self.write_picture(name, None).map_err(io::Error::other)
    }

    pub fn save(&mut self, player: Uuid, worn: Option<&Worn>) -> io::Result<()> {
        self.write(player, worn).map_err(io::Error::other)
    }

    fn read_pictures(&self) -> rusqlite::Result<BTreeMap<String, Picture>> {
        self.connection
            .prepare(LOAD_PICTURES)?
            .query_map([], read_picture)?
            .collect()
    }

    fn read_players(
        &self,
        pictures: &BTreeMap<String, Picture>,
    ) -> rusqlite::Result<HashMap<Uuid, Worn>> {
        self.connection
            .prepare(LOAD)?
            .query_map([], |row| read_player(row, pictures))?
            .filter_map(Result::transpose)
            .collect()
    }

    fn write_picture(&mut self, name: &str, picture: Option<&Picture>) -> rusqlite::Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(DELETE_PICTURE, [name])?;
        transaction.execute(DELETE_BIG_PICTURE, [name])?;
        if let Some(Picture { small, big }) = picture {
            transaction.execute(SAVE_PICTURE, params![name, small.width, &small.png[..]])?;
            if let Some(big) = big {
                transaction.execute(SAVE_BIG_PICTURE, params![name, big.width, &big.png[..]])?;
            }
        }
        transaction.commit()
    }

    fn write(&mut self, player: Uuid, worn: Option<&Worn>) -> rusqlite::Result<()> {
        let player = player.as_bytes().as_slice();
        let transaction = self.connection.transaction()?;
        transaction.execute(DELETE_BADGE, [player])?;
        transaction.execute(DELETE_TEXT, [player])?;
        if let Some(worn) = worn {
            transaction.execute(SAVE_BADGE, params![player, worn.id()])?;
        }
        if let Some(Worn::Text(text)) = worn {
            transaction.execute(
                SAVE_TEXT,
                params![
                    player,
                    text.text,
                    text.colour,
                    text.bold,
                    text.italic,
                    text.underline,
                    text.strikethrough,
                ],
            )?;
        }
        transaction.commit()
    }
}

fn read_picture(row: &Row) -> rusqlite::Result<(String, Picture)> {
    let big = match row.get::<_, Option<Vec<u8>>>(4)? {
        Some(png) => Some(Drawing::new(png, row.get(3)?, BIG)),
        None => None,
    };
    let small = Drawing::new(row.get(2)?, row.get(1)?, SMALL);
    Ok((row.get(0)?, Picture { small, big }))
}

fn read_player(
    row: &Row,
    pictures: &BTreeMap<String, Picture>,
) -> rusqlite::Result<Option<(Uuid, Worn)>> {
    let badge: String = row.get(1)?;
    let worn = match row.get(2)? {
        Some(text) => Some(Worn::Text(TextBadge {
            text,
            colour: row.get(3)?,
            bold: row.get(4)?,
            italic: row.get(5)?,
            underline: row.get(6)?,
            strikethrough: row.get(7)?,
        })),
        None => pictures
            .contains_key(&badge)
            .then_some(Worn::Picture(badge)),
    };
    let player = Uuid::from_bytes(row.get(0)?);
    Ok(worn.map(|worn| (player, worn)))
}
