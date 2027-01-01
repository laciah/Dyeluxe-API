use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use actix_web::web::Bytes;
use uuid::Uuid;

use crate::{
    badges::Worn,
    pictures::{MOST_PICTURES, Picture},
    saved::Database,
};

pub enum Given {
    Done,
    Wears(Worn),
    Gone,
}

pub enum Added {
    Done,
    Sharper,
    Taken,
    Full,
}

pub enum Deleted {
    Done,
    Unknown,
    Worn(Vec<Uuid>),
}

struct State {
    database: Database,
    pictures: BTreeMap<String, Picture>,
    picture_list: Arc<str>,
    players: HashMap<Uuid, Worn>,
    list: Arc<str>,
}

pub struct BadgeList {
    state: Mutex<State>,
}

impl BadgeList {
    pub fn load(file: &Path) -> io::Result<BadgeList> {
        let database = Database::open(file)?;
        let pictures = database.load_pictures()?;
        let players = database.load_players(&pictures)?;
        Ok(BadgeList {
            state: Mutex::new(State {
                database,
                picture_list: write_pictures(&pictures),
                pictures,
                list: write_players(&players),
                players,
            }),
        })
    }

    pub fn list(&self) -> Arc<str> {
        self.state().list.clone()
    }

    pub fn list_pictures(&self) -> Arc<str> {
        self.state().picture_list.clone()
    }

    pub fn list_names(&self) -> Vec<String> {
        self.state().pictures.keys().cloned().collect()
    }

    pub fn find(&self, id: &str) -> Option<Worn> {
        self.state()
            .pictures
            .contains_key(id)
            .then(|| Worn::Picture(id.to_owned()))
    }

    pub fn find_png(&self, file: &str) -> Option<Bytes> {
        self.state()
            .pictures
            .values()
            .flat_map(Picture::drawings)
            .find(|drawing| drawing.file == file)
            .map(|drawing| drawing.png.clone())
    }

    pub fn give(&self, player: Uuid, badge: Worn) -> io::Result<Given> {
        self.put_on(player, None, badge)
    }

    pub fn replace(&self, player: Uuid, old: &Worn, new: Worn) -> io::Result<Given> {
        self.put_on(player, Some(old), new)
    }

    fn put_on(&self, player: Uuid, replaced: Option<&Worn>, badge: Worn) -> io::Result<Given> {
        let mut state = self.state();
        if let Some(worn) = state.players.get(&player)
            && Some(worn) != replaced
        {
            return Ok(Given::Wears(worn.clone()));
        }
        if let Worn::Picture(name) = &badge
            && !state.pictures.contains_key(name)
        {
            return Ok(Given::Gone);
        }
        state.database.save(player, Some(&badge))?;
        state.players.insert(player, badge);
        state.list = write_players(&state.players);
        Ok(Given::Done)
    }

    pub fn remove(&self, player: Uuid, id: &str) -> io::Result<Option<Worn>> {
        let mut state = self.state();
        let worn = state.players.get(&player).cloned();
        if worn.as_ref().is_some_and(|worn| worn.id() == id) {
            state.database.save(player, None)?;
            state.players.remove(&player);
            state.list = write_players(&state.players);
        }
        Ok(worn)
    }

    pub fn add(&self, name: &str, picture: Picture) -> io::Result<Added> {
        let mut state = self.state();
        let added = match state.pictures.get(name) {
            Some(old) if old.big.is_none() && picture.big.is_some() => Added::Sharper,
            Some(_) => return Ok(Added::Taken),
            None if state.pictures.len() >= MOST_PICTURES => return Ok(Added::Full),
            None => Added::Done,
        };
        state.database.save_picture(name, &picture)?;
        state.pictures.insert(name.to_owned(), picture);
        state.picture_list = write_pictures(&state.pictures);
        Ok(added)
    }

    pub fn delete(&self, name: &str) -> io::Result<Deleted> {
        let mut state = self.state();
        if !state.pictures.contains_key(name) {
            return Ok(Deleted::Unknown);
        }
        let mut wearers: Vec<_> = state
            .players
            .iter()
            .filter(|(_, worn)| matches!(worn, Worn::Picture(id) if id == name))
            .map(|(&player, _)| player)
            .collect();
        if !wearers.is_empty() {
            wearers.sort();
            return Ok(Deleted::Worn(wearers));
        }
        state.database.delete_picture(name)?;
        state.pictures.remove(name);
        state.picture_list = write_pictures(&state.pictures);
        Ok(Deleted::Done)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn write_players(players: &HashMap<Uuid, Worn>) -> Arc<str> {
    let sorted: BTreeMap<_, _> = players.iter().collect();
    serde_json::to_string(&sorted).unwrap_or_default().into()
}

fn write_pictures(pictures: &BTreeMap<String, Picture>) -> Arc<str> {
    serde_json::to_string(pictures).unwrap_or_default().into()
}
