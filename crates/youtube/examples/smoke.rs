//! Plays a public video end to end against the real YouTube, without a sign-in:
//! `smoke <tools dir> <work dir> [video id]`. Prints what each step gave.

use std::time::Instant;

use tachyon_youtube::{Feed, PlayOpts, YouTube, YouTubeConfig};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let id = a.get(3).cloned().unwrap_or_else(|| "aqz-KE-bpKQ".into());
    let yt = YouTube::new(YouTubeConfig {
        ffmpeg: std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()),
        work_dir: a[2].clone().into(),
        tools_dir: a[1].clone().into(),
        encoder: "libx264".into(),
        max_sessions: 2,
    })
    .await?;
    println!("tools: {:?}", yt.status().await);
    let t = Instant::now();
    match yt.search("big buck bunny", None, 5).await {
        Ok(l) => println!(
            "search: {} results in {:?}, first {:?}",
            l.value.entries.len(),
            t.elapsed(),
            l.value
                .entries
                .first()
                .map(|e| (&e.id, &e.title, &e.thumbnail))
        ),
        Err(e) => println!("search failed: {e}"),
    }
    let t = Instant::now();
    match yt.feed(Feed::Recommended, None, 5).await {
        Ok(l) => println!(
            "recommended: {} in {:?}",
            l.value.entries.len(),
            t.elapsed()
        ),
        Err(e) => println!("recommended failed: {e}"),
    }
    let t = Instant::now();
    match yt.channel("@BlenderStudio", None, 5).await {
        Ok(l) => println!(
            "channel: {:?} {} videos in {:?}",
            l.value
                .channel
                .as_ref()
                .map(|c| (&c.name, c.subscribers, c.avatar.is_some())),
            l.value.entries.len(),
            t.elapsed()
        ),
        Err(e) => println!("channel failed: {e}"),
    }
    let t = Instant::now();
    let p = yt
        .play(
            &id,
            None,
            PlayOpts {
                max_height: 1080,
                start_s: 120.0,
                mark_watched: false,
                profile: 0,
            },
        )
        .await?;
    println!(
        "play: ready in {:?}, start {} s, height {:?}, title {:?}",
        t.elapsed(),
        p.start_s,
        p.video.height,
        p.video.title
    );
    let mut last = 0usize;
    for i in 0..30 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let pl = match yt.file(&p.session, "index.m3u8").await {
            Ok((b, _)) => String::from_utf8_lossy(&b).to_string(),
            Err(_) => {
                println!("no playlist");
                break;
            }
        };
        let n = pl.matches("#EXTINF").count();
        if i == 0 {
            println!("{}", pl.lines().take(5).collect::<Vec<_>>().join(" | "));
        }
        if pl.contains("ENDLIST") {
            println!("finished: {n} segments after {}s", i + 1);
            break;
        }
        if i % 5 == 4 {
            println!("{}s: {n} segments ({} new)", i + 1, n - last);
            last = n;
        }
    }
    if let Ok((b, _)) = yt.file(&p.session, "seg_00003.m4s").await {
        println!("segment 3: {} bytes", b.len());
    }
    yt.stop(&p.session).await;
    Ok(())
}
