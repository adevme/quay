use iced::widget::{button, container, scrollable, svg, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector, color, theme::Palette};

pub const BG: Color = color!(0x161616);
pub const SIDEBAR: Color = color!(0x1d1d1d);
pub const SURFACE: Color = color!(0x262626);
pub const BORDER: Color = color!(0x333333);
pub const TEXT: Color = color!(0xe8e8e8);
pub const MUTED: Color = color!(0x939393);
pub const ACCENT: Color = color!(0x5b8cff);
pub const DANGER: Color = color!(0xff5f5f);

pub fn theme() -> Theme {
    Theme::custom(
        "quay",
        Palette {
            background: BG,
            text: TEXT,
            primary: ACCENT,
            success: color!(0x3ecf8e),
            warning: color!(0xf5a524),
            danger: DANGER,
        },
    )
}

fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn radius(r: f32) -> Border {
    Border {
        radius: r.into(),
        ..Border::default()
    }
}

pub fn sidebar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(SIDEBAR.into()),
        ..Default::default()
    }
}

pub fn statusbar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(SIDEBAR.into()),
        text_color: Some(MUTED),
        ..Default::default()
    }
}

pub fn row(selected: bool, hovered: bool, cut: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let bg = if selected {
            Some(alpha(ACCENT, 0.24).into())
        } else if hovered {
            Some(alpha(Color::WHITE, 0.045).into())
        } else {
            None
        };
        container::Style {
            background: bg,
            text_color: Some(if cut { MUTED } else { TEXT }),
            border: Border {
                radius: 6.0.into(),
                width: if selected { 1.0 } else { 0.0 },
                color: alpha(ACCENT, 0.45),
            },
            ..Default::default()
        }
    }
}

pub fn icon_button(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Some(SURFACE.into()),
        button::Status::Pressed => Some(BORDER.into()),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: if status == button::Status::Disabled {
            alpha(MUTED, 0.4)
        } else {
            TEXT
        },
        border: radius(7.0),
        ..Default::default()
    }
}

pub fn toggle_button(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, s| {
        let mut st = icon_button(t, s);
        if on {
            st.background = Some(alpha(ACCENT, 0.22).into());
        }
        st
    }
}

pub fn place(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            Some(alpha(ACCENT, 0.20).into())
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            Some(alpha(Color::WHITE, 0.05).into())
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: if active { TEXT } else { color!(0xc8c8c8) },
            border: radius(7.0),
            ..Default::default()
        }
    }
}

pub fn header_button(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: None,
        text_color: if status == button::Status::Hovered {
            TEXT
        } else {
            MUTED
        },
        ..Default::default()
    }
}

pub fn menu(_: &Theme) -> container::Style {
    container::Style {
        background: Some(SURFACE.into()),
        text_color: Some(TEXT),
        border: Border {
            radius: 9.0.into(),
            width: 1.0,
            color: BORDER,
        },
        shadow: Shadow {
            color: alpha(Color::BLACK, 0.45),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn menu_item(danger: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hovered
                .then(|| Background::Color(if danger { alpha(DANGER, 0.85) } else { ACCENT })),
            text_color: match status {
                button::Status::Disabled => alpha(MUTED, 0.5),
                _ if hovered => Color::WHITE,
                _ if danger => DANGER,
                _ => TEXT,
            },
            border: radius(6.0),
            ..Default::default()
        }
    }
}

pub fn danger_button(_: &Theme, status: button::Status) -> button::Style {
    let c = if status == button::Status::Hovered {
        color!(0xff7a7a)
    } else {
        DANGER
    };
    button::Style {
        background: Some(c.into()),
        text_color: Color::WHITE,
        border: radius(7.0),
        ..Default::default()
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: SURFACE.into(),
        border: Border {
            radius: 7.0.into(),
            width: 1.0,
            color: if focused { ACCENT } else { BORDER },
        },
        icon: MUTED,
        placeholder: color!(0x6b6b6b),
        value: TEXT,
        selection: alpha(ACCENT, 0.45),
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut s = scrollable::default(theme, status);
    let hovered = matches!(
        status,
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        } | scrollable::Status::Dragged { .. }
    );
    s.vertical_rail.background = None;
    s.vertical_rail.border = radius(4.0);
    s.vertical_rail.scroller.background =
        alpha(Color::WHITE, if hovered { 0.28 } else { 0.14 }).into();
    s.vertical_rail.scroller.border = radius(4.0);
    s
}

pub fn modal_backdrop(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(Color::BLACK, 0.5).into()),
        ..Default::default()
    }
}

pub fn tint(c: Color) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |_, _| svg::Style { color: Some(c) }
}

pub fn kind_color(k: crate::fsops::Kind) -> Color {
    use crate::fsops::Kind::*;
    match k {
        Folder => color!(0x6c9bff),
        Image => color!(0x4cc38a),
        Audio => color!(0xf0679e),
        Video => color!(0xa77bff),
        Archive => color!(0xf5a524),
        Code => color!(0x3cc6d4),
        Text => color!(0xb8bfcc),
        Document => color!(0xff7a6b),
        Exec => color!(0xe8c547),
        Other => color!(0x8e95a3),
    }
}

pub fn band(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(ACCENT, 0.15).into()),
        border: Border {
            radius: 3.0.into(),
            width: 1.0,
            color: alpha(ACCENT, 0.8),
        },
        ..Default::default()
    }
}

pub fn accent_button(_: &Theme, status: button::Status) -> button::Style {
    let c = if status == button::Status::Hovered {
        color!(0x7aa2ff)
    } else {
        ACCENT
    };
    button::Style {
        background: Some(c.into()),
        text_color: Color::WHITE,
        border: radius(7.0),
        ..Default::default()
    }
}

pub fn progress(_: &Theme) -> iced::widget::progress_bar::Style {
    iced::widget::progress_bar::Style {
        background: SURFACE.into(),
        bar: ACCENT.into(),
        border: radius(3.0),
    }
}

pub fn panel_progress(_: &Theme) -> iced::widget::progress_bar::Style {
    iced::widget::progress_bar::Style {
        background: BORDER.into(),
        bar: ACCENT.into(),
        border: radius(3.0),
    }
}

pub fn panel_button(theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Some(BORDER.into()),
        button::Status::Pressed => Some(SIDEBAR.into()),
        _ => None,
    };
    button::Style {
        background: bg,
        ..icon_button(theme, status)
    }
}

pub fn panel(theme: &Theme) -> container::Style {
    container::Style {
        shadow: Shadow::default(),
        ..menu(theme)
    }
}
