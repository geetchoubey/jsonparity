//! Deterministic, seeded JSON fixture generator for JSON Parity tests and
//! benchmarks (SPEC §20). No external dependencies: a small xoshiro256**
//! PRNG drives every choice, so a `(kind, seed, size)` triple always produces
//! the same bytes.
#![forbid(unsafe_code)]

use std::fmt::Write as _;

/// xoshiro256** seeded through SplitMix64.
#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        Rng {
            s: [next(), next(), next(), next()],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform in `0..n` (n > 0; slight modulo bias is irrelevant here).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }

    /// Uniform in `lo..hi`.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo).max(1) as u64) as i64
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    /// Uniform float in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Minimal JSON writer, minified or pretty (2-space indent).
#[derive(Debug)]
pub struct Writer {
    pub out: String,
    pretty: bool,
    first: Vec<bool>,
    after_key: bool,
    /// Change every `change_every`-th scalar leaf (0 = off), see
    /// [`generate_changed`].
    change_every: u64,
    leaves: u64,
    /// Bytes the changed leaves added (negative: removed), so `len()` and
    /// with it every size decision stays as in the unchanged document.
    extra: isize,
}

impl Writer {
    pub fn new(pretty: bool, capacity: usize) -> Writer {
        Writer {
            out: String::with_capacity(capacity),
            pretty,
            first: Vec::new(),
            after_key: false,
            change_every: 0,
            leaves: 0,
            extra: 0,
        }
    }

    /// The length of the unchanged document written so far.
    pub fn len(&self) -> usize {
        self.out.len().saturating_add_signed(-self.extra)
    }

    /// Replaces the leaf written since `start` when it is the middle one of
    /// each run of `change_every` leaves.
    fn leaf_done(&mut self, start: usize) {
        if self.change_every == 0 {
            return;
        }
        let k = self.leaves;
        self.leaves += 1;
        if k % self.change_every != self.change_every / 2 {
            return;
        }
        let replacement = changed_leaf(&self.out[start..], k);
        self.extra += replacement.len() as isize - (self.out.len() - start) as isize;
        self.out.truncate(start);
        self.out.push_str(&replacement);
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    fn newline(&mut self) {
        self.out.push('\n');
        for _ in 0..self.first.len() {
            self.out.push_str("  ");
        }
    }

    fn prefix(&mut self) {
        if std::mem::take(&mut self.after_key) {
            return;
        }
        let Some(first) = self.first.last_mut() else {
            return;
        };
        if !*first {
            self.out.push(',');
        }
        *first = false;
        if self.pretty {
            self.newline();
        }
    }

    pub fn begin_object(&mut self) {
        self.prefix();
        self.out.push('{');
        self.first.push(true);
    }

    pub fn begin_array(&mut self) {
        self.prefix();
        self.out.push('[');
        self.first.push(true);
    }

    fn end(&mut self, c: char) {
        let empty = self.first.pop().unwrap_or(true);
        if self.pretty && !empty {
            self.newline();
        }
        self.out.push(c);
    }

    pub fn end_object(&mut self) {
        self.end('}');
    }

    pub fn end_array(&mut self) {
        self.end(']');
    }

    pub fn key(&mut self, k: &str) {
        self.prefix();
        write_string(&mut self.out, k);
        self.out.push(':');
        if self.pretty {
            self.out.push(' ');
        }
        self.after_key = true;
    }

    pub fn string(&mut self, s: &str) {
        self.prefix();
        let start = self.out.len();
        write_string(&mut self.out, s);
        self.leaf_done(start);
    }

    /// Writes pre-formatted JSON text (numbers, literals).
    pub fn raw(&mut self, text: &str) {
        self.prefix();
        let start = self.out.len();
        self.out.push_str(text);
        self.leaf_done(start);
    }

    pub fn int(&mut self, v: i64) {
        self.prefix();
        let start = self.out.len();
        let _ = write!(self.out, "{v}");
        self.leaf_done(start);
    }

    pub fn uint(&mut self, v: u64) {
        self.prefix();
        let start = self.out.len();
        let _ = write!(self.out, "{v}");
        self.leaf_done(start);
    }

    pub fn float(&mut self, v: f64, decimals: usize) {
        self.prefix();
        let start = self.out.len();
        let _ = write!(self.out, "{v:.decimals$}");
        self.leaf_done(start);
    }

    pub fn bool(&mut self, v: bool) {
        self.raw(if v { "true" } else { "false" });
    }

    pub fn null(&mut self) {
        self.raw("null");
    }
}

/// A different value for a leaf: of the same kind, except `null` (which
/// becomes a number, a type change).
fn changed_leaf(original: &str, k: u64) -> String {
    match original {
        "true" => "false".to_owned(),
        "false" => "true".to_owned(),
        s if s.starts_with('"') => format!("\"changed {k}\""),
        _ => format!("{}", 1_000_000_007 + k),
    }
}

/// Writes `s` as a JSON string literal, escaping as `JSON.stringify` does.
pub fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

const WORDS: [&str; 24] = [
    "the",
    "quick",
    "brown",
    "fox",
    "jumps",
    "over",
    "lazy",
    "dog",
    "lorem",
    "ipsum",
    "dolor",
    "amet",
    "café",
    "naïve",
    "日本語",
    "テスト",
    "こんにちは",
    "Ünïcödé",
    "emoji😀",
    "tab\there",
    "line\nbreak",
    "\"quoted\"",
    "back\\slash",
    "data",
];

const NAMES: [&str; 10] = [
    "Ann", "Bob", "Chloé", "Dmitri", "Eve", "Fumiko", "Günter", "Hana", "Ivan", "José",
];

fn sentence(rng: &mut Rng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(rng.pick(&WORDS));
    }
    s
}

fn hex_color(rng: &mut Rng) -> String {
    format!("{:06X}", rng.below(0x100_0000))
}

/// Fixture kinds (SPEC §20 benchmark list plus the nativejson-like shapes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Twitter-search-like: tweets with nested users and entities.
    Twitter,
    /// canada.json-like: GeoJSON polygons, number-heavy.
    Canada,
    /// citm_catalog-like: wide objects keyed by numeric strings.
    Citm,
    /// One very wide object.
    WideObject,
    /// Deeply nested containers.
    DeepNesting,
    /// Array of records with an `id` field.
    Records,
    /// Array mixing scalars, arrays and objects with and without ids.
    MixedArray,
    /// Long strings with escapes and non-ASCII text.
    StringHeavy,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Twitter,
        Kind::Canada,
        Kind::Citm,
        Kind::WideObject,
        Kind::DeepNesting,
        Kind::Records,
        Kind::MixedArray,
        Kind::StringHeavy,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Twitter => "twitter",
            Kind::Canada => "canada",
            Kind::Citm => "citm",
            Kind::WideObject => "wide-object",
            Kind::DeepNesting => "deep-nesting",
            Kind::Records => "records",
            Kind::MixedArray => "mixed-array",
            Kind::StringHeavy => "string-heavy",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Generates a document of roughly `target_bytes` (it stops at the first
/// item boundary past the target).
pub fn generate(kind: Kind, seed: u64, target_bytes: usize, pretty: bool) -> String {
    generate_changed(kind, seed, target_bytes, pretty, 0)
}

/// [`generate`] with every `change_every`-th scalar leaf replaced by a
/// different value (0 = none; 100 changes 1% of the leaves). The structure,
/// keys and all other values match `generate` with the same arguments, so
/// the two documents form a diff benchmark pair (SPEC §20).
pub fn generate_changed(
    kind: Kind,
    seed: u64,
    target_bytes: usize,
    pretty: bool,
    change_every: u64,
) -> String {
    let mut rng = Rng::new(seed ^ (kind as u64).wrapping_mul(0x51_7CC1_B727_220A));
    let mut w = Writer::new(pretty, target_bytes + target_bytes / 8);
    w.change_every = change_every;
    match kind {
        Kind::Twitter => twitter(&mut rng, &mut w, target_bytes),
        Kind::Canada => canada(&mut rng, &mut w, target_bytes),
        Kind::Citm => citm(&mut rng, &mut w, target_bytes),
        Kind::WideObject => wide_object(&mut rng, &mut w, target_bytes),
        Kind::DeepNesting => deep_nesting(&mut rng, &mut w, target_bytes),
        Kind::Records => records(&mut rng, &mut w, target_bytes),
        Kind::MixedArray => mixed_array(&mut rng, &mut w, target_bytes),
        Kind::StringHeavy => string_heavy(&mut rng, &mut w, target_bytes),
    }
    w.out
}

fn twitter(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_object();
    w.key("statuses");
    w.begin_array();
    let mut id = 505_874_924_095_815_681u64;
    while w.len() < target {
        id += rng.below(1_000_000);
        tweet(rng, w, id);
    }
    w.end_array();
    w.key("search_metadata");
    w.begin_object();
    w.key("completed_in");
    w.float(0.087, 3);
    w.key("max_id");
    w.uint(id);
    w.key("query");
    w.string("%E4%B8%80");
    w.key("count");
    w.int(100);
    w.end_object();
    w.end_object();
}

fn tweet(rng: &mut Rng, w: &mut Writer, id: u64) {
    w.begin_object();
    w.key("metadata");
    w.begin_object();
    w.key("result_type");
    w.string("recent");
    w.key("iso_language_code");
    w.string(rng.pick(&["ja", "en", "es", "de"]));
    w.end_object();
    w.key("created_at");
    w.string("Sun Aug 31 00:29:15 +0000 2014");
    w.key("id");
    w.uint(id);
    w.key("id_str");
    w.string(&id.to_string());
    w.key("text");
    let words = 4 + rng.below(16) as usize;
    w.string(&sentence(rng, words));
    w.key("source");
    w.string("<a href=\"https://mobile.twitter.com\" rel=\"nofollow\">Mobile Web (M2)</a>");
    w.key("truncated");
    w.bool(false);
    w.key("in_reply_to_status_id");
    if rng.chance(30) {
        w.uint(id - rng.below(100_000));
    } else {
        w.null();
    }
    w.key("in_reply_to_screen_name");
    w.null();
    w.key("user");
    user(rng, w);
    w.key("geo");
    w.null();
    w.key("coordinates");
    w.null();
    w.key("place");
    w.null();
    w.key("retweet_count");
    w.uint(rng.below(500));
    w.key("favorite_count");
    w.uint(rng.below(500));
    w.key("entities");
    entities(rng, w);
    w.key("favorited");
    w.bool(rng.chance(10));
    w.key("retweeted");
    w.bool(rng.chance(10));
    w.key("lang");
    w.string("ja");
    w.end_object();
}

fn user(rng: &mut Rng, w: &mut Writer) {
    let uid = 1_186_275_104 + rng.below(1_000_000_000);
    w.begin_object();
    w.key("id");
    w.uint(uid);
    w.key("id_str");
    w.string(&uid.to_string());
    w.key("name");
    w.string(rng.pick(&NAMES));
    w.key("screen_name");
    w.string(&format!("user_{}", rng.below(100_000)));
    w.key("location");
    w.string(rng.pick(&["", "東京", "Paris", "São Paulo"]));
    w.key("description");
    let words = 3 + rng.below(12) as usize;
    w.string(&sentence(rng, words));
    w.key("url");
    w.null();
    w.key("entities");
    w.begin_object();
    w.key("description");
    w.begin_object();
    w.key("urls");
    w.begin_array();
    w.end_array();
    w.end_object();
    w.end_object();
    w.key("protected");
    w.bool(false);
    for k in [
        "followers_count",
        "friends_count",
        "listed_count",
        "favourites_count",
        "statuses_count",
    ] {
        w.key(k);
        w.uint(rng.below(100_000));
    }
    w.key("utc_offset");
    if rng.chance(50) {
        w.int(rng.range(-12, 13) * 3600);
    } else {
        w.null();
    }
    w.key("geo_enabled");
    w.bool(rng.chance(30));
    w.key("verified");
    w.bool(rng.chance(5));
    w.key("profile_background_color");
    w.string(&hex_color(rng));
    w.key("profile_image_url_https");
    w.string(&format!(
        "https://pbs.twimg.com/profile_images/{}/normal.jpeg",
        rng.below(1u64 << 40)
    ));
    w.key("default_profile");
    w.bool(rng.chance(50));
    w.end_object();
}

fn entities(rng: &mut Rng, w: &mut Writer) {
    w.begin_object();
    w.key("hashtags");
    w.begin_array();
    for _ in 0..rng.below(3) {
        w.begin_object();
        w.key("text");
        w.string(rng.pick(&WORDS));
        w.key("indices");
        indices(rng, w);
        w.end_object();
    }
    w.end_array();
    w.key("symbols");
    w.begin_array();
    w.end_array();
    w.key("urls");
    w.begin_array();
    w.end_array();
    w.key("user_mentions");
    w.begin_array();
    for _ in 0..rng.below(3) {
        let uid = rng.below(3_000_000_000);
        w.begin_object();
        w.key("screen_name");
        w.string(&format!("m_{}", rng.below(10_000)));
        w.key("name");
        w.string(rng.pick(&NAMES));
        w.key("id");
        w.uint(uid);
        w.key("id_str");
        w.string(&uid.to_string());
        w.key("indices");
        indices(rng, w);
        w.end_object();
    }
    w.end_array();
    w.end_object();
}

fn indices(rng: &mut Rng, w: &mut Writer) {
    let a = rng.below(100);
    w.begin_array();
    w.uint(a);
    w.uint(a + 1 + rng.below(20));
    w.end_array();
}

fn canada(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_object();
    w.key("type");
    w.string("FeatureCollection");
    w.key("features");
    w.begin_array();
    w.begin_object();
    w.key("type");
    w.string("Feature");
    w.key("properties");
    w.begin_object();
    w.key("name");
    w.string("Canada");
    w.end_object();
    w.key("geometry");
    w.begin_object();
    w.key("type");
    w.string("Polygon");
    w.key("coordinates");
    w.begin_array();
    let (mut lon, mut lat) = (-65.613_617, 43.420_273);
    while w.len() < target {
        w.begin_array();
        for _ in 0..(100 + rng.below(400)) {
            lon += (rng.unit() - 0.5) * 0.01;
            lat += (rng.unit() - 0.5) * 0.01;
            w.begin_array();
            w.float(lon, 15);
            w.float(lat, 15);
            w.end_array();
        }
        w.end_array();
    }
    w.end_array();
    w.end_object();
    w.end_object();
    w.end_array();
    w.end_object();
}

const AREA_NAMES: [&str; 6] = [
    "Arrière-scène central",
    "1er balcon central",
    "2ème balcon bergerie cour",
    "Parterre côté jardin",
    "Loge",
    "Fosse",
];

fn citm(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_object();
    w.key("areaNames");
    w.begin_object();
    for i in 0..200u64 {
        w.key(&(205_705_993 + i * 7).to_string());
        w.string(rng.pick(&AREA_NAMES));
    }
    w.end_object();
    w.key("events");
    w.begin_object();
    let mut id = 138_586_341u64;
    while w.len() < target {
        id += 1 + rng.below(50);
        w.key(&id.to_string());
        citm_event(rng, w, id);
    }
    w.end_object();
    w.key("venueNames");
    w.begin_object();
    w.key("PLEYEL_PLEYEL");
    w.string("Salle Pleyel");
    w.end_object();
    w.end_object();
}

fn citm_event(rng: &mut Rng, w: &mut Writer, id: u64) {
    w.begin_object();
    w.key("description");
    w.null();
    w.key("id");
    w.uint(id);
    w.key("logo");
    if rng.chance(30) {
        w.string(&format!(
            "/images/UE0AAAAACEKo{}AAAAVDSVRK",
            rng.below(1000)
        ));
    } else {
        w.null();
    }
    w.key("name");
    let words = 2 + rng.below(5) as usize;
    w.string(&sentence(rng, words));
    w.key("subTopicIds");
    w.begin_array();
    for _ in 0..rng.below(5) {
        w.uint(337_184_269 + rng.below(100));
    }
    w.end_array();
    w.key("subjectCode");
    w.null();
    w.key("subtitle");
    w.null();
    w.key("topicIds");
    w.begin_array();
    for _ in 0..rng.below(4) {
        w.uint(107_888_604 + rng.below(1_000_000));
    }
    w.end_array();
    w.end_object();
}

fn scalar(rng: &mut Rng, w: &mut Writer) {
    match rng.below(6) {
        0 => w.int(rng.range(-1_000_000, 1_000_000)),
        1 => w.float(rng.unit() * 1000.0 - 500.0, 1 + rng.below(8) as usize),
        2 => w.bool(rng.chance(50)),
        3 => w.null(),
        _ => {
            let words = 1 + rng.below(4) as usize;
            w.string(&sentence(rng, words));
        }
    }
}

fn wide_object(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_object();
    let mut i = 0u64;
    while w.len() < target {
        w.key(&format!("key_{i:07}"));
        scalar(rng, w);
        i += 1;
    }
    w.end_object();
}

fn deep_nesting(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_array();
    while w.len() < target {
        let depth = 100 + rng.below(800) as usize;
        let mut kinds = Vec::with_capacity(depth);
        for _ in 0..depth {
            let obj = rng.chance(50);
            kinds.push(obj);
            if obj {
                w.begin_object();
                w.key("child");
            } else {
                w.begin_array();
                scalar(rng, w);
            }
        }
        scalar(rng, w);
        for obj in kinds.into_iter().rev() {
            if obj {
                w.end_object();
            } else {
                w.end_array();
            }
        }
    }
    w.end_array();
}

fn record(rng: &mut Rng, w: &mut Writer, id: u64) {
    w.begin_object();
    w.key("id");
    w.uint(id);
    w.key("name");
    w.string(rng.pick(&NAMES));
    w.key("email");
    w.string(&format!("user{id}@example.com"));
    w.key("score");
    w.float(rng.unit() * 100.0, 3);
    w.key("active");
    w.bool(rng.chance(70));
    w.key("tags");
    w.begin_array();
    for _ in 0..rng.below(4) {
        w.string(rng.pick(&WORDS));
    }
    w.end_array();
    w.key("address");
    w.begin_object();
    w.key("city");
    w.string(rng.pick(&["Berlin", "Zürich", "大阪", "Lyon"]));
    w.key("zip");
    w.string(&format!("{:05}", rng.below(100_000)));
    w.end_object();
    w.end_object();
}

fn records(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_array();
    let mut id = 1u64;
    while w.len() < target {
        record(rng, w, id);
        id += 1;
    }
    w.end_array();
}

fn mixed_array(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_array();
    let mut id = 1u64;
    while w.len() < target {
        match rng.below(5) {
            0 => scalar(rng, w),
            1 => {
                w.begin_array();
                for _ in 0..rng.below(5) {
                    scalar(rng, w);
                }
                w.end_array();
            }
            2 => {
                w.begin_object();
                w.key("value");
                scalar(rng, w);
                w.end_object();
            }
            _ => {
                record(rng, w, id);
                id += 1;
            }
        }
    }
    w.end_array();
}

fn string_heavy(rng: &mut Rng, w: &mut Writer, target: usize) {
    w.begin_array();
    while w.len() < target {
        let words = 20 + rng.below(200) as usize;
        let mut s = sentence(rng, words);
        if rng.chance(20) {
            s.push('\u{1}');
        }
        w.string(&s);
    }
    w.end_array();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_sized() {
        for kind in Kind::ALL {
            let a = generate(kind, 7, 20_000, false);
            let b = generate(kind, 7, 20_000, false);
            assert_eq!(a, b, "{}", kind.name());
            assert!(a.len() >= 20_000, "{}", kind.name());
            assert_ne!(a, generate(kind, 8, 20_000, false));
            assert_eq!(Kind::from_name(kind.name()), Some(kind));
        }
    }

    #[test]
    fn changed_leaves_keep_the_structure() {
        for kind in Kind::ALL {
            let a = generate(kind, 3, 50_000, false);
            let b = generate_changed(kind, 3, 50_000, false, 10);
            assert_ne!(a, b, "{}", kind.name());
            assert_eq!(a, generate_changed(kind, 3, 50_000, false, 0));
            let structure = |s: &str| s.bytes().filter(|c| b"{}[]".contains(c)).count();
            assert!(structure(&b) >= structure(&a), "{}", kind.name());
        }
    }

    #[test]
    fn pretty_output_is_indented() {
        let s = generate(Kind::Records, 1, 100, true);
        assert!(s.starts_with("[\n  {\n    \"id\": 1,"));
    }
}
