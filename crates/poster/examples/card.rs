//! cargo run -p tachyon-poster --example card -- <poster image or -> <backdrop image or -> <out.jpg>
use tachyon_poster::card::{render_jpeg, Card};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let read = |p: &String| (p != "-").then(|| std::fs::read(p).unwrap());
    let card = Card {
        label: std::env::var("CARD_LABEL").unwrap_or_else(|_| "Movie".into()),
        title: std::env::var("CARD_TITLE").unwrap_or_else(|_| "The Martian".into()),
        rating: Some(7.7),
        facts: vec!["2015".into(), "2h 24m".into(), "PG-13".into()],
        genres: vec!["Drama".into(), "Adventure".into(), "Science Fiction".into()],
        synopsis: "During a manned mission to Mars, Astronaut Mark Watney is presumed dead after a fierce storm and left behind by his crew. But Watney has survived and finds himself stranded and alone on the hostile planet.".into(),
        directed_by: "Ridley Scott".into(),
        starring: "Matt Damon, Jessica Chastain, Kristen Wiig".into(),
    };
    std::fs::write(
        &a[3],
        render_jpeg(&card, read(&a[1]).as_deref(), read(&a[2]).as_deref()),
    )
    .unwrap();
}
