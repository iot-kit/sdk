use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use qrcode::render::svg;
use qrcode::QrCode;

use super::onboarding::ClaimCode;

const CLAIM_SCHEME: &str = "cavo://device-claim/v1";

pub fn claim_uri(cloud_origin: &str, device_id: &str, claim: &ClaimCode) -> String {
    format!(
        "{CLAIM_SCHEME}?cloud={}&device_id={}&claim_token={}&expires_at={}",
        encode(cloud_origin),
        encode(device_id),
        encode(&claim.token),
        encode(&claim.expires_at),
    )
}

pub fn render_svg(uri: &str) -> Result<Vec<u8>, String> {
    let code = QrCode::new(uri.as_bytes()).map_err(|_| "claim URI exceeds QR capacity")?;
    let document = code
        .render::<svg::Color>()
        .quiet_zone(true)
        .min_dimensions(240, 240)
        .dark_color(svg::Color("#173F3C"))
        .light_color(svg::Color("#FFFFFF"))
        .build();
    Ok(document.into_bytes())
}

fn encode(value: &str) -> String {
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_uri_matches_the_frozen_envelope_and_encodes_every_value() {
        let claim = ClaimCode {
            token: "short/token+proof".to_string(),
            pin: "12345678".to_string(),
            expires_at: "2026-11-18T12:34:56+08:00".to_string(),
        };
        let uri = claim_uri(
            "https://cloud.example:8443",
            "device/name with spaces",
            &claim,
        );
        assert_eq!(
            uri,
            "cavo://device-claim/v1?cloud=https%3A%2F%2Fcloud%2Eexample%3A8443&device_id=device%2Fname%20with%20spaces&claim_token=short%2Ftoken%2Bproof&expires_at=2026%2D11%2D18T12%3A34%3A56%2B08%3A00"
        );
        assert!(!uri.contains(&claim.pin));
    }

    #[test]
    fn qr_svg_is_generated_by_the_encoder_without_embedding_claim_text() {
        let svg = String::from_utf8(render_svg("cavo://device-claim/v1?x=y").unwrap()).unwrap();
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(!svg.contains("device-claim"));
    }
}
