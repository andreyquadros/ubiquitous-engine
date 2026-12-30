//! The landscapes that come with Takeo, to put behind a recording: a project that uses one looks the same on any
//! computer.
//!
//! To add one: its line in [`ALL`], and the two files that `assets/scenery/build.py` makes of the picture.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Mountains,
    Water,
    Desert,
    Sky,
    Green,
    Abstract,
}
impl Category {
    /// In Portuguese and in English.
    pub fn name(self) -> [&'static str; 2] {
        match self {
            Category::Mountains => ["Montanhas", "Mountains"],
            Category::Water => ["Água", "Water"],
            Category::Desert => ["Deserto", "Desert"],
            Category::Sky => ["Céu", "Sky"],
            Category::Green => ["Verde", "Green"],
            Category::Abstract => ["Abstrato", "Abstract"],
        }
    }
}

pub struct Scenery {
    /// Kept in the projects: it never changes.
    pub slug: &'static str,
    pub category: Category,
    /// In Portuguese and in English.
    pub name: [&'static str; 2],
    /// JPEG, 640×360: opens in an instant.
    pub thumb: &'static [u8],
}

macro_rules! scenery {
    ($category:ident, $slug:literal, $pt:literal, $en:literal) => {
        Scenery {
            slug: $slug,
            category: Category::$category,
            name: [$pt, $en],
            thumb: include_bytes!(concat!("../../../assets/scenery/thumbs/", $slug, ".jpg")),
        }
    };
}
/// Those of one category are together.
pub static ALL: &[Scenery] = &[
    scenery!(Mountains, "alpine-lake", "Lago alpino", "Alpine lake"),
    scenery!(Mountains, "golden-ridges", "Serras douradas", "Golden ridges"),
    scenery!(
        Mountains,
        "blue-hour-peaks",
        "Picos na hora azul",
        "Blue hour peaks"
    ),
    scenery!(Mountains, "misty-valley", "Vale com névoa", "Misty valley"),
    scenery!(Water, "turquoise-cove", "Enseada turquesa", "Turquoise cove"),
    scenery!(Water, "lagoon", "Lagoa", "Lagoon"),
    scenery!(Water, "fjord", "Fiorde", "Fjord"),
    scenery!(Water, "black-beach", "Praia negra", "Black beach"),
    scenery!(Desert, "dunes", "Dunas", "Dunes"),
    scenery!(Desert, "red-canyon", "Cânion vermelho", "Red canyon"),
    scenery!(Desert, "salt-mirror", "Espelho de sal", "Salt mirror"),
    scenery!(Sky, "aurora", "Aurora boreal", "Northern lights"),
    scenery!(Sky, "milky-way", "Via Láctea", "Milky Way"),
    scenery!(Sky, "sea-of-clouds", "Mar de nuvens", "Sea of clouds"),
    scenery!(Sky, "pastel-clouds", "Nuvens em tons pastel", "Pastel clouds"),
    scenery!(Green, "forest-light", "Luz na floresta", "Forest light"),
    scenery!(Green, "rolling-hills", "Colinas verdes", "Rolling hills"),
    scenery!(Green, "wildflowers", "Flores do campo", "Wildflowers"),
    scenery!(Abstract, "silk-coral", "Seda coral", "Coral silk"),
    scenery!(Abstract, "silk-ocean", "Seda oceano", "Ocean silk"),
    scenery!(Abstract, "violet-bloom", "Flor violeta", "Violet bloom"),
    scenery!(Abstract, "silk-emerald", "Seda esmeralda", "Emerald silk"),
    scenery!(Abstract, "glass-night", "Vidro à noite", "Glass at night"),
    scenery!(Abstract, "soft-dawn", "Amanhecer suave", "Soft dawn"),
];

/// Comes before the slug where a project keeps the name of a picture file.
pub const PREFIX: &str = "builtin:scenery/";

impl Scenery {
    pub fn path(&self) -> String {
        format!("{PREFIX}{}", self.slug)
    }
    /// WebP, 3840×2160.
    pub fn full(&self) -> std::io::Result<Vec<u8>> {
        std::fs::read(folder()?.join(format!("{}.webp", self.slug)))
    }
}
/// The large pictures are once in an installation, for its two programs. Inside of each they would weigh twice, and again
/// in every update.
fn folder() -> std::io::Result<PathBuf> {
    let program = std::env::current_exe()?.canonicalize()?;
    // On the Mac they are in `Contents/Resources`, next to the folder of each program. On Windows they are next to the
    // app, and the command line is one folder below.
    let near = program.ancestors().skip(1).take(2);
    let mut places: Vec<_> = near
        .flat_map(|d| [d.join("Resources/scenery"), d.join("scenery")])
        .collect();
    // Not in a packaged program: where it is built and tried, this would hide that they are missing in the package.
    if option_env!("TAKEO_VERSION").is_none() {
        places.push(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/scenery").into());
    }
    let found = places.into_iter().find(|p| p.is_dir());
    found.ok_or_else(|| std::io::Error::other("the landscapes are not with the program"))
}
pub fn find(slug: &str) -> Option<&'static Scenery> {
    ALL.iter().find(|s| s.slug == slug)
}
/// `None` for the person's own pictures, and for a landscape that only a newer Takeo has.
pub fn from_path(path: &str) -> Option<&'static Scenery> {
    find(path.strip_prefix(PREFIX)?)
}
/// One list per category.
pub fn categories() -> impl Iterator<Item = &'static [Scenery]> {
    ALL.chunk_by(|a, b| a.category == b.category)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops::thumbnail;

    #[test]
    fn a_path_finds_its_landscape() {
        for s in ALL {
            assert_eq!(
                from_path(&s.path()).map(|f| f.name),
                Some(s.name),
                "twice: {}",
                s.slug
            );
        }
        for path in [
            "",
            "aurora",
            "media/aurora.webp",
            "builtin:scenery/",
            "builtin:scenery/moon",
        ] {
            assert!(from_path(path).is_none(), "{path}");
        }
        let names: Vec<_> = categories().map(|c| c[0].category.name()[1]).collect();
        assert_eq!(
            names,
            ["Mountains", "Water", "Desert", "Sky", "Green", "Abstract"]
        );
    }

    #[test]
    fn every_landscape_is_4k_and_comes_with_its_own_thumbnail() {
        let check = |s: &Scenery| {
            let open = |bytes: &[u8]| image::load_from_memory(bytes).expect(s.slug).into_rgb8();
            let (full, thumb) = (open(&s.full().expect(s.slug)), open(s.thumb));
            assert_eq!(full.dimensions(), (3840, 2160), "{}", s.slug);
            assert_eq!(thumb.dimensions(), (640, 360), "{}", s.slug);
            let (a, b) = (thumbnail(&full, 64, 36), thumbnail(&thumb, 64, 36));
            let apart: usize = a.iter().zip(b.iter()).map(|(a, b)| a.abs_diff(*b) as usize).sum();
            assert!(
                apart < 2 * a.len(),
                "{}: the thumbnail is of another picture",
                s.slug
            );
        };
        // Opening a 4K picture takes a while: one core for each part.
        std::thread::scope(|t| {
            for part in ALL.chunks(ALL.len().div_ceil(4)) {
                t.spawn(move || part.iter().for_each(check));
            }
        });
    }
}
