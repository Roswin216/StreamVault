use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use qrcode::render::svg;
use qrcode::QrCode;
use serde::{Deserialize, Serialize};

use crate::error::{Result, TelegramError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrLoginChallenge {
    pub login_url: String,
    pub svg: String,
    pub expires_at: i32,
}

/// Build a `tg://login?token=...` URL and crisp SVG QR code for scanning with Telegram Mobile.
pub fn build_qr_challenge(token: &[u8], expires_at: i32) -> Result<QrLoginChallenge> {
    let encoded = URL_SAFE_NO_PAD.encode(token);
    let login_url = format!("tg://login?token={encoded}");
    let code = QrCode::new(login_url.as_bytes())
        .map_err(|e| TelegramError::Auth(format!("QR generation failed: {e}")))?;

    let svg_markup = code
        .render::<svg::Color>()
        .min_dimensions(240, 240)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build();

    Ok(QrLoginChallenge {
        login_url,
        svg: svg_markup,
        expires_at,
    })
}

/// Render a compact Unicode half-block QR code for terminal CLI sign-in.
pub fn render_qr_terminal(login_url: &str) -> Result<String> {
    let code = QrCode::new(login_url.as_bytes())
        .map_err(|e| TelegramError::Auth(format!("QR generation failed: {e}")))?;
    Ok(code
        .render::<qrcode::render::unicode::Dense1x2>()
        .dark_color(qrcode::render::unicode::Dense1x2::Light)
        .light_color(qrcode::render::unicode::Dense1x2::Dark)
        .build())
}
