use dioxus::prelude::*;
use folio_core::NavRoute;

const SQUIRCLE: &str = "M 38,0 H 90 C 104,0 112,0 119.8,8.2 C 128,16 128,24 128,38 V 90 C 128,104 128,112 119.8,119.8 C 112,128 104,128 90,128 H 38 C 24,128 16,128 8.2,119.8 C 0,112 0,104 0,90 V 38 C 0,24 0,16 8.2,8.2 C 16,0 24,0 38,0 Z";

/// 原版 Folio 128x128 品牌徽标（深蓝至莫兰迪豆沙红渐变 + 星轨 + 展开书卷）
#[component]
pub fn BrandMark(#[props(default = 36)] size: u32) -> Element {
    let size_px = format!("{size}px");
    rsx! {
        svg {
            xmlns: "http://www.w3.org/2000/svg",
            view_box: "0 0 128 128",
            fill: "none",
            width: "{size_px}",
            height: "{size_px}",
            defs {
                clipPath { id: "clip-folio",
                    path { d: "{SQUIRCLE}" }
                }
                linearGradient {
                    id: "bg-folio",
                    x1: "64", y1: "0", x2: "64", y2: "128",
                    gradient_units: "userSpaceOnUse",
                    stop { offset: "0%", stop_color: "#1E2436" }
                    stop { offset: "50%", stop_color: "#382737" }
                    stop { offset: "100%", stop_color: "#8A4249" }
                }
                radialGradient {
                    id: "glow-folio",
                    cx: "64", cy: "74", r: "54",
                    gradient_units: "userSpaceOnUse",
                    stop { offset: "0%", stop_color: "#DF7A80", stop_opacity: "0.50" }
                    stop { offset: "55%", stop_color: "#9E5256", stop_opacity: "0.18" }
                    stop { offset: "100%", stop_color: "#1E2436", stop_opacity: "0" }
                }
                linearGradient {
                    id: "pageL-folio",
                    x1: "24", y1: "62", x2: "64", y2: "96",
                    gradient_units: "userSpaceOnUse",
                    stop { offset: "0%", stop_color: "#FFFFFF" }
                    stop { offset: "100%", stop_color: "#EFE5D6" }
                }
                linearGradient {
                    id: "pageR-folio",
                    x1: "64", y1: "62", x2: "104", y2: "96",
                    gradient_units: "userSpaceOnUse",
                    stop { offset: "0%", stop_color: "#FAF3E8" }
                    stop { offset: "100%", stop_color: "#DFD1BE" }
                }
            }
            g { clip_path: "url(#clip-folio)",
                path { d: "{SQUIRCLE}", fill: "url(#bg-folio)" }
                path { d: "{SQUIRCLE}", fill: "url(#glow-folio)" }
            }
            path {
                d: "M 29.76,54.12 A 36,11.5 -18 0 1 98.24,31.88",
                stroke: "#F8DDA6",
                stroke_opacity: "0.35",
                stroke_width: "2"
            }
            path {
                d: "M 64,17.5 L 69.2,37.8 L 89.5,43 L 69.2,48.2 L 64,68.5 L 58.8,48.2 L 38.5,43 L 58.8,37.8 Z",
                fill: "#F2C882"
            }
            path {
                d: "M 98.24,31.88 A 36,11.5 -18 0 1 29.76,54.12",
                stroke: "#FCE3B0",
                stroke_opacity: "0.82",
                stroke_width: "2.1"
            }
            circle { cx: "93.7", cy: "38.5", r: "2.3", fill: "#FFF6E0" }
            path {
                d: "M 64,74 C 52,64.5 37,63 23,68 L 25,91 C 38,86.5 52,88 64,97 Z",
                fill: "url(#pageL-folio)"
            }
            path {
                d: "M 64,74 C 76,64.5 91,63 105,68 L 103,91 C 90,86.5 76,88 64,97 Z",
                fill: "url(#pageR-folio)"
            }
            path {
                d: "M 64,74.5 V 96.4",
                stroke: "#CEBFA9",
                stroke_width: "1.3",
                stroke_linecap: "round"
            }
            path {
                d: "M 28,96.5 C 40,93 53,95 64,103 C 75,95 88,93 100,96.5",
                stroke: "#F7DDA8",
                stroke_width: "2.8",
                stroke_linecap: "round",
                stroke_linejoin: "round"
            }
        }
    }
}

/// 13 个侧栏模块的轻量级语义矢量图标
#[component]
pub fn NavIcon(route: NavRoute) -> Element {
    match route {
        NavRoute::Dashboard => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                rect { x: "3", y: "3", width: "7", height: "9", rx: "1.5" }
                rect { x: "14", y: "3", width: "7", height: "5", rx: "1.5" }
                rect { x: "14", y: "12", width: "7", height: "9", rx: "1.5" }
                rect { x: "3", y: "16", width: "7", height: "5", rx: "1.5" }
            }
        },
        NavRoute::Ledger => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M3 3v18h18" }
                path { d: "M18 17V9" }
                path { d: "M13 17V5" }
                path { d: "M8 17v-3" }
            }
        },
        NavRoute::Writings => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M12 19l7-7 3 3-7 7-3-3z" }
                path { d: "M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z" }
            }
        },
        NavRoute::Projects => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.93a2 2 0 0 1-1.66-.9l-.82-1.2A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z" }
            }
        },
        NavRoute::Meetings => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                rect { x: "3", y: "4", width: "18", height: "18", rx: "2" }
                path { d: "M16 2v4M8 2v4M3 10h18" }
            }
        },
        NavRoute::Teaching => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M22 10v6M2 10l10-5 10 5-10 5z" }
                path { d: "M6 12v5c3 3 9 3 12 0v-5" }
            }
        },
        NavRoute::Ideas => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5" }
                path { d: "M9 18h6M10 22h4" }
            }
        },
        NavRoute::Feeds => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M4 11a9 9 0 0 1 9 9" }
                path { d: "M4 4a16 16 0 0 1 16 16" }
                circle { cx: "5", cy: "19", r: "1" }
            }
        },
        NavRoute::Journals => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z" }
                path { d: "M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z" }
            }
        },
        NavRoute::Achievements => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                circle { cx: "12", cy: "8", r: "6" }
                path { d: "M15.477 12.89 17 22l-5-3-5 3 1.523-9.11" }
            }
        },
        NavRoute::Groups => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
                circle { cx: "9", cy: "7", r: "4" }
                path { d: "M22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75" }
            }
        },
        NavRoute::Trash => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                path { d: "M3 6h18M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" }
            }
        },
        NavRoute::Settings => rsx! {
            svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9",
                circle { cx: "12", cy: "12", r: "3" }
                path { d: "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" }
            }
        },
    }
}
