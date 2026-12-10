//! Real HDHomeRun devices: finding them on the network, scanning for channels, and reading
//! their tuner status (signal strength and quality).

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Serialize;

use crate::discovery::{self, DiscoveredDevice};
use crate::hdhr::{parse_lineup_status, parse_status, scan_source, ScanStatus, TunerSignal};
use crate::{LiveTv, LiveTvError, Result};

/// `/status.json` of one tuner, as the admin page shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalReport {
    /// False for software tuners and devices without `/status.json`.
    pub supported: bool,
    pub tuners: Vec<TunerSignal>,
    pub error: Option<String>,
}

/// `host:port` of a URL without the scheme and a default port, lower-cased, for comparing addresses.
fn host_key(url: &str) -> String {
    let u = url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let u = u.split('/').next().unwrap_or("");
    u.trim_end_matches(":80").to_ascii_lowercase()
}

/// Marks the devices that already have a tuner (by address).
pub fn mark_added(devices: &mut [DiscoveredDevice], tuner_urls: &[String]) {
    let have: HashSet<String> = tuner_urls.iter().map(|u| host_key(u)).collect();
    for d in devices {
        d.added = have.contains(&host_key(&d.base_url));
    }
}

impl LiveTv {
    /// Finds HDHomeRun devices: a UDP broadcast on the LAN, plus a probe of
    /// `http://<address>/discover.json` for each address given (for networks that block broadcasts).
    pub async fn discover_tuners(&self, addresses: &[String]) -> Result<Vec<DiscoveredDevice>> {
        let http = self.core.http.clone();
        let udp = match discovery::udp_discover(Duration::from_millis(1500)).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("UDP discovery failed ({e}); only probing the addresses given");
                vec![]
            }
        };
        let mut tasks = tokio::task::JoinSet::new();
        for d in udp {
            let http = http.clone();
            tasks.spawn(async move { Some(discovery::enrich(&http, d, "udp").await) });
        }
        for a in addresses.iter().filter(|a| !a.trim().is_empty()).take(16) {
            let (http, a) = (http.clone(), a.clone());
            tasks.spawn(async move { discovery::http_probe(&http, &a).await });
        }
        let mut found: Vec<DiscoveredDevice> = vec![];
        while let Some(r) = tasks.join_next().await {
            if let Ok(Some(d)) = r {
                if !found.iter().any(|f| {
                    f.device_id.eq_ignore_ascii_case(&d.device_id)
                        || host_key(&f.base_url) == host_key(&d.base_url)
                }) {
                    found.push(d);
                }
            }
        }
        found.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        let urls: Vec<String> = self
            .core
            .store
            .tuners()
            .await?
            .into_iter()
            .map(|t| t.url)
            .collect();
        mark_added(&mut found, &urls);
        Ok(found)
    }

    async fn hdhr_base(&self, id: i64) -> Result<String> {
        let t = self
            .core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        if t.kind != "hdhomerun" {
            return Err(LiveTvError::Invalid(
                "only HDHomeRun tuners can scan for channels".into(),
            ));
        }
        Ok(t.url.trim_end_matches('/').to_string())
    }

    /// Starts a channel scan on the device (`source`: Antenna or Cable).
    pub async fn scan_start(&self, id: i64, source: &str) -> Result<ScanStatus> {
        let base = self.hdhr_base(id).await?;
        let source = scan_source(source)
            .ok_or_else(|| LiveTvError::Invalid("source must be Antenna or Cable".into()))?;
        let res = self
            .core
            .http
            .post(format!("{base}/lineup.post?scan=start&source={source}"))
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| LiveTvError::Failed(format!("the tuner didn't answer: {e}")))?;
        if !res.status().is_success() {
            return Err(LiveTvError::Failed(format!(
                "the tuner refused to scan (HTTP {}); it may not support scanning or be busy",
                res.status().as_u16()
            )));
        }
        self.core.scanning.lock().unwrap().insert(id);
        let mut st = self.scan_status(id).await.unwrap_or_default();
        st.scanning = true;
        st.source = Some(source.to_string());
        Ok(st)
    }

    /// Progress of the scan. When a scan started here has finished, the lineup is refreshed.
    pub async fn scan_status(&self, id: i64) -> Result<ScanStatus> {
        let base = self.hdhr_base(id).await?;
        let res = self
            .core
            .http
            .get(format!("{base}/lineup_status.json"))
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| LiveTvError::Failed(format!("the tuner has no scan status: {e}")))?;
        let body = res
            .text()
            .await
            .map_err(|e| LiveTvError::Failed(e.to_string()))?;
        let st = parse_lineup_status(&body)
            .map_err(|e| LiveTvError::Failed(format!("unreadable scan status: {e}")))?;
        if !st.scanning && self.core.scanning.lock().unwrap().remove(&id) {
            self.refresh_in_background(Some(id));
            self.core.dvr_dirty.store(true, Ordering::Relaxed);
        }
        Ok(st)
    }

    /// Per-tuner status of the device: channel, signal strength and quality, who is streaming.
    pub async fn tuner_signal(&self, id: i64) -> Result<SignalReport> {
        let t = self
            .core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        if t.kind != "hdhomerun" {
            return Ok(SignalReport {
                supported: false,
                tuners: vec![],
                error: None,
            });
        }
        let url = format!("{}/status.json", t.url.trim_end_matches('/'));
        let body = async {
            self.core
                .http
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
        }
        .await;
        Ok(match body {
            Err(e) => SignalReport {
                supported: false,
                tuners: vec![],
                error: Some(format!("the tuner didn't answer: {e}")),
            },
            Ok(b) => match parse_status(&b) {
                Ok(tuners) => SignalReport {
                    supported: true,
                    tuners,
                    error: None,
                },
                Err(_) => SignalReport {
                    supported: false,
                    tuners: vec![],
                    error: None,
                },
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_devices_are_recognised_by_address() {
        let mk = |id: &str, url: &str| DiscoveredDevice {
            device_id: id.into(),
            base_url: url.into(),
            ..Default::default()
        };
        let mut d = vec![
            mk("A", "http://192.168.1.50"),
            mk("B", "http://192.168.1.51:80"),
            mk("C", "http://192.168.1.52:5004"),
        ];
        mark_added(
            &mut d,
            &[
                "http://192.168.1.50:80/".into(),
                "http://192.168.1.52".into(),
                "http://192.168.1.51/".into(),
            ],
        );
        assert_eq!(
            d.iter().map(|d| d.added).collect::<Vec<_>>(),
            [true, true, false]
        );
    }
}
