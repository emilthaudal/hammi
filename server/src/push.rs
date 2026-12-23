//! Web Push delivery over VAPID. Builds encrypted requests with the web-push crate and sends them with reqwest.

use std::time::Duration;

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::redirect::Policy;
use web_push::{
    request_builder, ContentEncoding, PartialVapidSignatureBuilder, SubscriptionInfo, VapidSignatureBuilder,
    WebPushMessageBuilder,
};

use crate::db::PushSub;
use crate::notify::Note;

/// The push services of Apple, Google, Mozilla and Microsoft. jmt17.google.com is for Chrome's beta, dev and canary.
pub const HOSTS: &str = "push.apple.com fcm.googleapis.com jmt17.google.com push.services.mozilla.com notify.windows.com";

/// Whether this is an https address at one of `hosts` or below it. Without this, anyone logged in could make the server
/// send requests to any address.
pub fn known_service(endpoint: &str, hosts: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else { return false };
    let host = url.host_str().unwrap_or("");
    // Only as a browser writes it, so nothing else can read another host in it.
    url.as_str() == endpoint
        && url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && hosts.split_whitespace().any(|known| host.strip_suffix(known).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

pub struct Pusher {
    private_key: String,
    pub public_key: String,
    subject: String,
    http: reqwest::Client,
}

pub enum Delivery {
    Sent,
    /// The browser dropped the subscription; delete it.
    Gone,
}

impl Pusher {
    pub fn new(private_key: String, public_key: String, subject: String) -> Result<Self> {
        VapidSignatureBuilder::from_base64_no_sub(&private_key).context("VAPID_PRIVATE_KEY is not a valid key")?;
        // A redirect could lead anywhere, see `known_service`.
        let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).redirect(Policy::none()).build()?;
        Ok(Pusher { private_key, public_key, subject, http })
    }

    pub async fn send(&self, sub: &PushSub, note: &Note) -> Result<Delivery> {
        let info = SubscriptionInfo::new(sub.endpoint.as_str(), sub.p256dh.as_str(), sub.auth.as_str());
        let mut sig = VapidSignatureBuilder::from_base64(&self.private_key, &info)?;
        sig.add_claim("sub", self.subject.as_str());
        let payload = serde_json::to_vec(note)?;

        let mut msg = WebPushMessageBuilder::new(&info);
        msg.set_payload(ContentEncoding::Aes128Gcm, &payload);
        msg.set_vapid_signature(sig.build()?);
        msg.set_ttl(12 * 3600);
        let req = request_builder::build_request::<Vec<u8>>(msg.build()?);

        let mut out = self.http.post(req.uri().to_string()).body(req.body().clone());
        for (k, v) in req.headers() {
            out = out.header(k.as_str(), v.as_bytes());
        }
        // The URL is the subscription's secret; keep it out of the logs.
        let res = out.send().await.map_err(reqwest::Error::without_url)?;
        match res.status().as_u16() {
            200..=299 => Ok(Delivery::Sent),
            404 | 410 => Ok(Delivery::Gone),
            code => anyhow::bail!("push service returned {code}"),
        }
    }
}

/// Print a fresh VAPID key pair for the env vars.
pub fn gen_vapid() -> Result<()> {
    let private = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    let public: PartialVapidSignatureBuilder = VapidSignatureBuilder::from_base64_no_sub(&private)?;
    println!("VAPID_PRIVATE_KEY={private}");
    println!("VAPID_PUBLIC_KEY={}", URL_SAFE_NO_PAD.encode(public.get_public_key()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_known_push_services() {
        for good in [
            "https://web.push.apple.com/QGuQyavXutnMH",
            "https://fcm.googleapis.com/fcm/send/c1KrmpTuRm:APA91bHd-_x",
            "https://jmt17.google.com/fcm/send/c1KrmpTuRm:APA91bHd-_x",
            "https://updates.push.services.mozilla.com/wpush/v2/gAAAAA",
            "https://wns2-par02p.notify.windows.com/w/?token=BQYAAAD%2fabc%3d%3d",
        ] {
            assert!(known_service(good, HOSTS), "{good}");
        }
        for bad in [
            "http://fcm.googleapis.com/x", "https://evilpush.apple.com/x", "https://push.apple.com.evil.example/x",
            "https://fcm.googleapis.com@evil.example/x", "https://me@fcm.googleapis.com/x", "https://fcm.googleapis.com:8443/x",
            "https://evil.example\\@fcm.googleapis.com/x", "https://fcm.googleapis.com\\.evil.example/x", "https://fcm.googleapis.com./x",
            "https://googleapis.com/x", "https://google.com/x", "https://evil-jmt17.google.com/x", "https://127.0.0.1/x", "https://evil.example/fcm.googleapis.com", "fcm.googleapis.com", "",
        ] {
            assert!(!known_service(bad, HOSTS), "{bad}");
        }
    }
}
