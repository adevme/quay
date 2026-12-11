use iced::widget::svg::Handle;
use std::sync::LazyLock;

macro_rules! icon {
    ($name:ident, $body:expr) => {
        pub static $name: LazyLock<Handle> = LazyLock::new(|| {
            Handle::from_memory(
                concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
                    $body,
                    "</svg>"
                )
                .as_bytes(),
            )
        });
    };
}

icon!(
    SIDEBAR,
    r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>"#
);
icon!(BACK, r#"<path d="M15 5l-7 7 7 7"/>"#);
icon!(FORWARD, r#"<path d="M9 5l7 7-7 7"/>"#);
icon!(UP, r#"<path d="M5 15l7-7 7 7"/>"#);
icon!(
    SEARCH,
    r#"<circle cx="10.5" cy="10.5" r="7.5"/><path d="m16 16 5 5"/>"#
);
icon!(
    REFRESH,
    r#"<path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/>"#
);
icon!(
    LIST,
    r#"<path d="M8 6h12M8 12h12M8 18h12"/><path d="M4 6h.01M4 12h.01M4 18h.01" stroke-width="2.6"/>"#
);
icon!(
    GRID,
    r#"<rect x="4" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5"/>"#
);
icon!(
    EYE,
    r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#
);
icon!(
    EYE_OFF,
    r#"<path d="M2 12s3.5-7 10-7c2 0 3.7.6 5.1 1.6M22 12s-3.5 7-10 7c-2 0-3.7-.6-5.1-1.6"/><path d="M4 4l16 16"/>"#
);
icon!(
    WINDOW,
    r#"<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M3 9h18"/>"#
);
icon!(
    NEW_FOLDER,
    r#"<path d="M3 7.5A2 2 0 0 1 5 5.5h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 11v5M9.5 13.5h5"/>"#
);
icon!(CHEV_UP, r#"<path d="M7 14l5-5 5 5"/>"#);
icon!(CHEV_DOWN, r#"<path d="M7 10l5 5 5-5"/>"#);

icon!(P_HOME, r#"<path d="M4 11l8-7 8 7v9h-5v-6H9v6H4z"/>"#);
icon!(
    P_DESKTOP,
    r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#
);
icon!(
    P_DOCS,
    r#"<path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4M9 12h6M9 16h6"/>"#
);
icon!(P_DOWNLOADS, r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#);
icon!(
    P_MUSIC,
    r#"<path d="M9 18V6l11-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="17.5" cy="16" r="2.5"/>"#
);
icon!(
    P_PICTURES,
    r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="9" cy="10" r="1.8"/><path d="M21 16l-5-5-9 9"/>"#
);
icon!(
    P_VIDEOS,
    r#"<rect x="3" y="5" width="13" height="14" rx="2.5"/><path d="M16 10l5-3v10l-5-3"/>"#
);
icon!(
    P_DRIVE,
    r#"<rect x="3" y="13" width="18" height="7" rx="2"/><path d="M5 13l2.5-8h9L19 13"/><path d="M7 16.5h.01M10 16.5h.01" stroke-width="2.6"/>"#
);
icon!(P_BOOKMARK, r#"<path d="M6 3h12v18l-6-4.5L6 21z"/>"#);
icon!(
    P_TRASH,
    r#"<path d="M4 7h16M10 11v6M14 11v6"/><path d="M6 7l1 13h10l1-13"/><path d="M9 7V4h6v3"/>"#
);

pub static FOLDER: LazyLock<Handle> = LazyLock::new(|| {
    Handle::from_memory(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="black" d="M3 6.5A2.5 2.5 0 0 1 5.5 4h4.2c.7 0 1.3.3 1.8.8L13 6.3h5.5A2.5 2.5 0 0 1 21 8.8v8.7a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5z"/></svg>"##.as_bytes(),
    )
});

pub static FILE: LazyLock<Handle> = LazyLock::new(|| {
    Handle::from_memory(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="black" fill-rule="evenodd" d="M6.5 2h7.3c.5 0 1 .2 1.4.6l4.2 4.2c.4.4.6.9.6 1.4v11.3a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2zM14 3.5V7a1 1 0 0 0 1 1h3.5z"/></svg>"##.as_bytes(),
    )
});
