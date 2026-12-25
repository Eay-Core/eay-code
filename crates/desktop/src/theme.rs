//! The colours of eay-workspace and eay-sweep.

use eayui_core::{ColorRole, EayTheme};

pub fn brand(dark: bool) -> EayTheme {
    let (base, accent, colors) = if dark {
        (
            EayTheme::dark(),
            "#E0A458",
            [
                (ColorRole::Canvas, "#0A0B0E"),
                (ColorRole::Surface, "#101217"),
                (ColorRole::Elevated, "#171A22"),
                (ColorRole::Border, "#212530"),
                (ColorRole::BorderStrong, "#2E3444"),
                (ColorRole::FocusRing, "#E0A458"),
                (ColorRole::Text, "#F1EFE9"),
                (ColorRole::TextSecondary, "#C7C4BC"),
                (ColorRole::TextMuted, "#8B91A1"),
                (ColorRole::OnAccent, "#0A0B0E"),
            ]
            .to_vec(),
        )
    } else {
        (
            EayTheme::light(),
            "#B45309",
            [
                (ColorRole::Canvas, "#FAFAF8"),
                (ColorRole::Surface, "#FFFFFF"),
                (ColorRole::Elevated, "#F2F1EC"),
                (ColorRole::Border, "#E4E2DC"),
                (ColorRole::FocusRing, "#B45309"),
                (ColorRole::Text, "#141518"),
                (ColorRole::TextMuted, "#686B78"),
                (ColorRole::OnAccent, "#FFFFFF"),
            ]
            .to_vec(),
        )
    };
    colors
        .into_iter()
        .fold(
            base.to_builder().accent_hex(accent),
            |theme, (role, hex)| theme.color_hex(role, hex),
        )
        .build()
        .unwrap_or(base)
}
