//! Running ffmpeg: bounded in time, at low priority, never touching stdin.

use std::process::Stdio;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// What an ffmpeg run printed.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: String,
}

fn command(ffmpeg: &str, args: &[String], niced: bool) -> Command {
    let mut c = if niced && cfg!(unix) {
        let mut c = Command::new("nice");
        c.args(["-n", "15", ffmpeg]);
        c
    } else {
        Command::new(ffmpeg)
    };
    c.args(["-hide_banner", "-nostdin"]).args(args);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    c
}

/// Run ffmpeg with `args` (after `-hide_banner -nostdin`), collecting stdout (capped at
/// `max_stdout` bytes: the rest is discarded) and stderr. Killed after `timeout`.
pub async fn run(
    ffmpeg: &str,
    args: &[String],
    timeout: Duration,
    max_stdout: usize,
) -> Result<Output> {
    let mut child = match command(ffmpeg, args, true).spawn() {
        Ok(c) => c,
        // no `nice` here: run it directly
        Err(_) => command(ffmpeg, args, false)
            .spawn()
            .with_context(|| format!("cannot run {ffmpeg}"))?,
    };
    let mut out = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let mut err = child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?;
    let work = async {
        let read_out = async {
            let mut buf = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let n = out.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                if buf.len() < max_stdout {
                    let take = n.min(max_stdout - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
            Ok::<_, std::io::Error>(buf)
        };
        let read_err = async {
            let mut buf = Vec::new();
            err.read_to_end(&mut buf).await?;
            Ok::<_, std::io::Error>(buf)
        };
        let (o, e) = tokio::try_join!(read_out, read_err)?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((o, e, status))
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(Ok((stdout, stderr, status))) => {
            let stderr = String::from_utf8_lossy(&stderr).into_owned();
            if !status.success() {
                let tail: String = stderr
                    .lines()
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" | ");
                return Err(anyhow!("ffmpeg exited with {status}: {tail}"));
            }
            Ok(Output { stdout, stderr })
        }
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(anyhow!("ffmpeg timed out after {}s", timeout.as_secs())),
    }
}

/// Whether this ffmpeg can write the chromaprint format.
pub async fn has_chromaprint(ffmpeg: &str) -> bool {
    match run(
        ffmpeg,
        &["-muxers".into()],
        Duration::from_secs(15),
        1 << 20,
    )
    .await
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .lines()
            .any(|l| l.split_whitespace().nth(1) == Some("chromaprint")),
        Err(_) => false,
    }
}

/// Whether `ffmpeg` runs at all.
pub async fn available(ffmpeg: &str) -> bool {
    run(
        ffmpeg,
        &["-version".into()],
        Duration::from_secs(10),
        1 << 16,
    )
    .await
    .is_ok()
}
