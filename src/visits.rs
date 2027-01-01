use std::sync::Arc;

use actix_web::{
    HttpResponse,
    http::header::{CACHE_CONTROL, ContentType},
    web,
};

use crate::owners::BadgeList;

pub const BADGES_PATH: &str = "/v2/badges";
pub const PICTURES_PATH: &str = "/v2/pictures";

const PICTURE_PATH: &str = "/v2/pictures/{file}.png";
const KEEP_FOR_A_MINUTE: &str = "public, max-age=60";
const KEEP_FOR_A_DAY: &str = "public, max-age=86400";
const NEVER_KEEP: &str = "no-store";

pub fn routes(config: &mut web::ServiceConfig) {
    config
        .service(web::resource(BADGES_PATH).route(web::get().to(show_badges)))
        .service(web::resource(PICTURES_PATH).route(web::get().to(show_pictures)))
        .service(web::resource(PICTURE_PATH).route(web::get().to(show_picture)));
}

async fn show_badges(badges: web::Data<BadgeList>) -> HttpResponse {
    show_list(&badges.list())
}

async fn show_pictures(badges: web::Data<BadgeList>) -> HttpResponse {
    show_list(&badges.list_pictures())
}

fn show_list(list: &Arc<str>) -> HttpResponse {
    HttpResponse::Ok()
        .insert_header((CACHE_CONTROL, KEEP_FOR_A_MINUTE))
        .insert_header(ContentType::json())
        .body(list.to_string())
}

async fn show_picture(file: web::Path<String>, badges: web::Data<BadgeList>) -> HttpResponse {
    match badges.find_png(&file) {
        Some(png) => HttpResponse::Ok()
            .insert_header((CACHE_CONTROL, KEEP_FOR_A_DAY))
            .insert_header(ContentType::png())
            .body(png),
        None => HttpResponse::NotFound()
            .insert_header((CACHE_CONTROL, NEVER_KEEP))
            .finish(),
    }
}
