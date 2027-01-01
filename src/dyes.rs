pub struct Dye {
    pub name: &'static str,
    pub color: u32,
}

const PICK_LENGTH: usize = 8;
const HEX: u32 = 16;

pub fn pick(hash: &str) -> &'static Dye {
    let number = u32::from_str_radix(&hash[..PICK_LENGTH], HEX).unwrap_or_default();
    &DYES[number as usize % DYES.len()]
}

const fn dye(name: &'static str, color: u32) -> Dye {
    Dye { name, color }
}

static DYES: &[Dye] = &[
    dye("Aquamarine Dye", 0x7fffd4),
    dye("Archfiend Dye", 0xb80036),
    dye("Bingo Blue Dye", 0x002fa7),
    dye("Bone Dye", 0xe3dac9),
    dye("Brass Dye", 0xb87333),
    dye("Brick Red Dye", 0xcb4154),
    dye("Byzantium Dye", 0x702963),
    dye("Carmine Dye", 0x960018),
    dye("Celadon Dye", 0xace1af),
    dye("Celeste Dye", 0xb2ffff),
    dye("Chocolate Dye", 0x7b3f00),
    dye("Cyclamen Dye", 0xf56fa1),
    dye("Dark Purple Dye", 0x301934),
    dye("Dung Dye", 0x4f2a2a),
    dye("Emerald Dye", 0x50c878),
    dye("Flame Dye", 0xe25822),
    dye("Fossil Dye", 0x866f12),
    dye("Frostbitten Dye", 0x09d8eb),
    dye("Holly Dye", 0x3c6746),
    dye("Iceberg Dye", 0x71a6d2),
    dye("Jade Dye", 0x00a86b),
    dye("Livid Dye", 0xceb7aa),
    dye("Mango Dye", 0xfdbe02),
    dye("Matcha Dye", 0x74a12e),
    dye("Midnight Dye", 0x50216c),
    dye("Mocha Dye", 0x967969),
    dye("Mythological Dye", 0x6f6f0c),
    dye("Nadeshiko Dye", 0xf6adc6),
    dye("Necron Dye", 0xe7413c),
    dye("Nyanza Dye", 0xe9ffdb),
    dye("Pearlescent Dye", 0x115555),
    dye("Pelt Dye", 0x50414c),
    dye("Periwinkle Dye", 0xccccff),
    dye("Pure Black Dye", 0x000000),
    dye("Pure Blue Dye", 0x0013ff),
    dye("Pure White Dye", 0xffffff),
    dye("Pure Yellow Dye", 0xfff700),
    dye("Sangria Dye", 0xd40808),
    dye("Secret Dye", 0x7d7d7d),
    dye("Tentacle Dye", 0x324d6c),
    dye("Treasure Dye", 0xfcd12a),
    dye("Wild Strawberry Dye", 0xff43a4),
];
