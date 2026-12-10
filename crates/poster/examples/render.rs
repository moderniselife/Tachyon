//! cargo run -p tachyon-poster --example render -- <frames dir> <name prefix> <title> <year> <out dir>
use tachyon_poster::{make, Info, Kind, Style};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (dir, prefix, title, year, out) = (&a[1], &a[2], &a[3], a[4].parse().ok(), &a[5]);
    let mut frames = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(prefix.as_str())
        })
        .collect();
    paths.sort_by_key(|p| {
        p.file_stem()
            .unwrap()
            .to_string_lossy()
            .rsplit('_')
            .next()
            .unwrap()
            .parse::<u32>()
            .unwrap_or(0)
    });
    for p in paths {
        frames.push(image::open(&p).unwrap().to_rgb8());
    }
    let tag = a.get(6).cloned();
    std::fs::create_dir_all(out).unwrap();
    for s in Style::ALL {
        let info = Info {
            title: title.clone(),
            year,
            kind: Kind::Movie,
            label: None,
            tagline: tag.clone(),
        };
        let p = make(&frames, &info, Some(s)).unwrap();
        p.save(format!("{out}/{prefix}-{}.jpg", s.name())).unwrap();
    }
    let info = Info {
        title: title.clone(),
        year,
        kind: Kind::Movie,
        label: None,
        tagline: None,
    };
    let ranked = tachyon_poster::rank(
        &frames
            .iter()
            .map(tachyon_poster::trim_bars)
            .collect::<Vec<_>>(),
    );
    for (i, f) in frames.iter().enumerate() {
        let m = tachyon_poster::measure(&tachyon_poster::trim_bars(f));
        println!("{i}: score {:.2} mean {:.2} con {:.2} sharp {:.0} col {:.2} skin {:.3} dark {:.2} faces {} area {:.3} text {}", m.score, m.mean, m.contrast, m.sharpness, m.colour, m.skin, m.dark, m.faces, m.face_area, m.text_lines);
    }
    println!(
        "ranked: {:?}",
        ranked
            .iter()
            .map(|(i, m)| (*i, (m.score * 100.0) as i32))
            .collect::<Vec<_>>()
    );
    println!(
        "auto: {:?}",
        tachyon_poster::choose_style(&ranked, tachyon_poster::seed_of(&info.title, info.year))
    );
}
