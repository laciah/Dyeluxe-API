use std::{
    net::{IpAddr, Ipv4Addr},
    time::{Duration, Instant},
};

use argon2::{Argon2, Params, PasswordHash, PasswordHasher};

use crate::password::{BLOCK_TIME, MOST_VISITORS, MOST_WRONG, Password, Verdict, read_hash};

const RIGHT: &str = "a-password-that-is-only-used-by-the-tests";
const HOME: &str = "192.0.2.1";
const SECOND: Duration = Duration::from_secs(1);

pub fn hash(password: &str) -> PasswordHash {
    let quick = Params::new(Params::MIN_M_COST, Params::MIN_T_COST, 1, None).unwrap();
    Argon2::from(quick)
        .hash_password_with_salt(password.as_bytes(), b"only-for-tests")
        .unwrap()
}

fn password() -> Password {
    Password::new(hash(RIGHT))
}

fn guess(password: &Password, given: &str, address: &str, now: Instant) -> Verdict {
    password.check(given, address.parse().unwrap(), now)
}

fn get_blocked(password: &Password, address: &str, now: Instant) {
    for _ in 0..MOST_WRONG {
        assert_eq!(guess(password, "wrong", address, now), Verdict::Wrong);
    }
}

#[actix_web::test]
async fn reads_hashes_made_by_the_argon2_program() {
    let made = "$argon2id$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$CTFhFdXPJO1aFaMaO6Mm5c8y7cJHAph8ArZWb2GRPPc";
    let password = Password::new(read_hash(made).unwrap());
    let now = Instant::now();

    assert_eq!(guess(&password, "Password", HOME, now), Verdict::Wrong);
    assert_eq!(guess(&password, "password", HOME, now), Verdict::Right);
}

#[actix_web::test]
async fn only_reads_whole_argon2id_hashes() {
    let whole = hash(RIGHT).to_string();
    let (no_hash, _) = whole.rsplit_once('$').unwrap();

    assert_eq!(read_hash(&whole), Some(hash(RIGHT)));
    for wrong in [
        "",
        RIGHT,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        no_hash,
        &whole[..whole.len() - 4],
        &whole.replace("v=19", "v=16"),
        &whole.replace("m=8", "m=1"),
        &whole.replace("argon2id", "argon2i"),
        &format!("'{whole}'"),
    ] {
        assert_eq!(read_hash(wrong), None, "{wrong}");
    }
}

#[actix_web::test]
async fn only_takes_the_right_password() {
    let password = password();
    let now = Instant::now();

    for wrong in ["", "wrong", &RIGHT[1..], &hash(RIGHT).to_string()] {
        assert_eq!(guess(&password, wrong, HOME, now), Verdict::Wrong);
    }
    assert_eq!(guess(&password, RIGHT, HOME, now), Verdict::Right);
}

#[actix_web::test]
async fn blocks_an_address_for_an_hour() {
    let password = password();
    let start = Instant::now();
    get_blocked(&password, HOME, start);

    assert_eq!(guess(&password, RIGHT, HOME, start), Verdict::Blocked);
    let almost = start + BLOCK_TIME - SECOND;
    assert_eq!(guess(&password, RIGHT, HOME, almost), Verdict::Blocked);
    assert_eq!(guess(&password, RIGHT, "192.0.2.2", start), Verdict::Right);

    let later = start + BLOCK_TIME;
    get_blocked(&password, HOME, later);
    assert_eq!(guess(&password, RIGHT, HOME, later), Verdict::Blocked);
}

#[actix_web::test]
async fn blocks_a_whole_home_network() {
    let password = password();
    let now = Instant::now();
    get_blocked(&password, "2001:db8:1::1", now);

    let same = guess(&password, RIGHT, "2001:db8:1:ffff::2", now);
    assert_eq!(same, Verdict::Blocked);
    let other = guess(&password, RIGHT, "2001:db8:2::1", now);
    assert_eq!(other, Verdict::Right);
}

#[actix_web::test]
async fn the_right_password_clears_old_mistakes() {
    let password = password();
    let now = Instant::now();
    for _ in 1..MOST_WRONG {
        guess(&password, "wrong", HOME, now);
    }

    assert_eq!(guess(&password, RIGHT, HOME, now), Verdict::Right);
    get_blocked(&password, HOME, now);
}

#[actix_web::test]
async fn forgetting_does_not_unblock_early() {
    let password = password();
    let start = Instant::now();
    get_blocked(&password, HOME, start);

    password.forget_old(start + BLOCK_TIME - SECOND);
    assert_eq!(guess(&password, RIGHT, HOME, start), Verdict::Blocked);
    password.forget_old(start + BLOCK_TIME);
    assert_eq!(guess(&password, RIGHT, HOME, start), Verdict::Right);
}

#[actix_web::test]
async fn takes_no_new_guessers_when_flooded() {
    let password = password();
    let now = Instant::now();
    for number in 0..MOST_VISITORS as u32 {
        password.check("wrong", IpAddr::from(Ipv4Addr::from(number)), now);
    }

    assert_eq!(guess(&password, "wrong", HOME, now), Verdict::Blocked);
    password.forget_old(now + BLOCK_TIME);
    assert_eq!(guess(&password, RIGHT, HOME, now), Verdict::Right);
}
