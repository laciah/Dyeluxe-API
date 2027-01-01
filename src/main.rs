mod badges;
mod bot;
mod builds;
mod dyes;
mod edits;
mod owners;
mod password;
mod pictures;
mod players;
mod saved;
mod settings;
mod shrink;
#[cfg(test)]
mod tests;
mod uploads;
mod util;
mod visits;

use std::{
    fs, io,
    sync::Arc,
    time::{Duration, Instant},
};

use actix_web::{App, HttpServer, middleware::NormalizePath, rt, web};
use actix_web_ratelimit::{RateLimit, config::RateLimitConfig, store::MemoryStore};

use owners::BadgeList;
use password::Password;
use settings::Settings;

const LOCAL_ADDRESS: &str = "127.0.0.1";
const CLEANUP_PAUSE: Duration = Duration::from_secs(60 * 60);
const FORGET_PAUSE: Duration = Duration::from_secs(60);
const MAX_REQUESTS: usize = 6;
const REQUEST_WINDOW_SECONDS: u64 = 30;

#[actix_web::main]
async fn main() -> io::Result<()> {
    let _ = dotenvy::dotenv();
    let settings = web::Data::new(Settings::load().map_err(io::Error::other)?);
    fs::create_dir_all(&settings.folder)?;
    let badges = web::Data::new(BadgeList::load(&settings.badges)?);
    let password = web::Data::new(Password::new(settings.password.clone()));

    let cleanup_settings = settings.clone();
    rt::spawn(async move {
        loop {
            builds::cleanup(&cleanup_settings);
            rt::time::sleep(CLEANUP_PAUSE).await;
        }
    });

    let guessed_password = password.clone();
    rt::spawn(async move {
        loop {
            rt::time::sleep(FORGET_PAUSE).await;
            let password = guessed_password.clone();
            let _ = web::block(move || password.forget_old(Instant::now())).await;
        }
    });

    match settings.bot.clone() {
        Some(bot_settings) => drop(rt::spawn(bot::run(bot_settings, badges.clone()))),
        None => println!("The Discord bot is off because it has no token"),
    }

    let address = (LOCAL_ADDRESS, settings.port);
    let uploaders = Arc::new(MemoryStore::new());
    println!("Dyeluxe API is running on {}:{}", address.0, address.1);

    HttpServer::new(move || {
        let limited_uploads = web::scope("")
            .wrap(RateLimit::new(
                RateLimitConfig::default()
                    .max_requests(MAX_REQUESTS)
                    .window_secs(REQUEST_WINDOW_SECONDS)
                    .id(|request| util::get_request_ip(request)),
                uploaders.clone(),
            ))
            .configure(builds::routes);
        App::new()
            .app_data(settings.clone())
            .app_data(badges.clone())
            .app_data(password.clone())
            .wrap(NormalizePath::trim())
            .configure(visits::routes)
            .configure(edits::routes)
            .service(limited_uploads)
    })
    .bind(address)?
    .run()
    .await
}
