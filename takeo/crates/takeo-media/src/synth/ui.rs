//! The made-up application of the demonstration: a dashboard, a list of reports, a form and a search box.

use super::paint::{hex, mix, Paint, Rgb};
use takeo_core::geom::Vec2;

// The story, in seconds.
pub const REPORTS: f32 = 4.75;
pub const NEW: f32 = 8.05;
pub const FIELD: f32 = 9.35;
pub const TYPING: f32 = 9.8;
pub const KEYSTROKE: f32 = 0.075;
pub const TYPED: &str = "Vendas do trimestre";
pub const TOGGLE: f32 = 13.6;
pub const CREATED: f32 = 15.3;
pub const SEARCH: f32 = 18.7;
pub const ENTER: f32 = 20.9;

const SIDE: f32 = 270.0;
const NAV: f32 = 150.0;
const MODAL: [f32; 4] = [610.0, 260.0, 700.0, 540.0];
const NEW_BUTTON: [f32; 4] = [1690.0, 132.0, 170.0, 56.0];
const FIELD_BOX: [f32; 4] = [660.0, 420.0, 600.0, 64.0];
const SWITCH: [f32; 4] = [1186.0, 542.0, 74.0, 40.0];
const CREATE: [f32; 4] = [1090.0, 700.0, 170.0, 58.0];

pub struct Targets {
    pub reports: Vec2,
    pub new: Vec2,
    pub field: Vec2,
    pub toggle: Vec2,
    pub create: Vec2,
    pub row: Vec2,
}
/// Where the hand goes, 0..1 of the screen.
pub fn targets() -> Targets {
    let c = |r: [f32; 4], x: f32, y: f32| Vec2::new((r[0] + r[2] * x) / 1920.0, (r[1] + r[3] * y) / 1080.0);
    Targets {
        reports: c([24.0, NAV + 68.0, SIDE - 48.0, 52.0], 0.45, 0.55),
        new: c(NEW_BUTTON, 0.52, 0.55),
        field: c(FIELD_BOX, 0.4, 0.55),
        toggle: c(SWITCH, 0.5, 0.5),
        create: c(CREATE, 0.5, 0.55),
        row: c([330.0, 300.0, 700.0, 72.0], 0.5, 0.5),
    }
}

/// Everything the picture depends on. Two equal states are the same picture.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// 0 is the dashboard and 1 the list of reports.
    page: f32,
    modal: f32,
    typed: usize,
    focus: bool,
    caret: bool,
    switch: f32,
    pressed: Option<u8>,
    row: f32,
    glow: f32,
    toast: f32,
    search: f32,
    query: usize,
    /// The report that opens at the end; its bars grow.
    report: f32,
    scroll: f32,
}
fn ramp(t: f32, from: f32, len: f32) -> f32 {
    let k = ((t - from) / len).clamp(0.0, 1.0);
    // Fast out, gentle in.
    1.0 - (1.0 - k).powi(3)
}
impl State {
    pub fn at(t: f32) -> Self {
        let press = [(REPORTS, 0u8), (NEW, 1), (TOGGLE, 2), (CREATED, 3)];
        let focus = (FIELD..TOGGLE).contains(&t);
        let typing = (TYPING..TYPING + KEYSTROKE * TYPED.chars().count() as f32).contains(&t);
        Self {
            page: ramp(t, REPORTS + 0.08, 0.3),
            modal: ramp(t, NEW + 0.1, 0.28) - ramp(t, CREATED + 0.12, 0.2),
            typed: (((t - TYPING) / KEYSTROKE).max(-1.0) + 1.0) as usize,
            focus,
            caret: focus && (typing || ((t - FIELD) / 0.53) as i32 % 2 == 0),
            switch: ramp(t, TOGGLE + 0.05, 0.18),
            pressed: press.iter().find(|p| (p.0..p.0 + 0.1).contains(&t)).map(|p| p.1),
            row: ramp(t, CREATED + 0.3, 0.35),
            glow: ramp(t, CREATED + 0.3, 0.2) - ramp(t, CREATED + 2.0, 0.8),
            toast: ramp(t, CREATED + 0.25, 0.3) - ramp(t, CREATED + 2.7, 0.3),
            search: ramp(t, SEARCH + 0.04, 0.22) - ramp(t, ENTER + 0.05, 0.15),
            query: ((t - SEARCH - 0.7) / 0.13).clamp(0.0, 6.0) as usize,
            report: ramp(t, ENTER + 0.15, 0.9),
            scroll: ramp(t, 17.25, 0.6) * 72.0 * (1.0 - ramp(t, 17.95, 0.4)),
        }
    }
}

const INK: Rgb = hex(0x1D2244);
const SOFT: Rgb = hex(0x7C84A6);
const LINE: Rgb = hex(0xE6E8F2);
const WHITE: Rgb = hex(0xFFFFFF);
const ORANGE: Rgb = hex(0xFF5A36);
const BLUE: Rgb = hex(0x4D6BFF);
const GREEN: Rgb = hex(0x21B573);
const BOLD: f32 = 0.17;
const TEXT: f32 = 0.125;

pub fn draw(s: &State, w: usize, h: usize) -> Vec<u8> {
    let mut p = Paint::new(w, h, hex(0xF4F5FB));
    if s.report < 1.0 {
        if s.page < 1.0 {
            dashboard(&mut p);
        }
        if s.page > 0.0 {
            // The new page covers the old one while it fades in.
            p.view = ([1095.0, 560.0], 1.0, s.page);
            p.rect([SIDE, 72.0, 1920.0 - SIDE, 1008.0], 0.0, hex(0xF4F5FB), 1.0);
            p.view = (
                [1095.0, 560.0 + 900.0 * (1.0 - s.page) * 0.0],
                0.985 + 0.015 * s.page,
                s.page,
            );
            reports(&mut p, s);
        }
    }
    if s.report > 0.0 {
        p.view = ([1095.0, 560.0], 1.0, (s.report * 3.0).min(1.0));
        report(&mut p, s.report);
    }
    p.view = ([0.0; 2], 1.0, 1.0);
    chrome(&mut p, s);
    if s.modal > 0.0 {
        p.rect([0.0, 0.0, 1920.0, 1080.0], 0.0, hex(0x12152E), 0.45 * s.modal);
        p.view = ([960.0, 530.0], 0.94 + 0.06 * s.modal, s.modal);
        modal(&mut p, s);
    }
    if s.toast > 0.0 {
        p.view = ([1650.0, 1000.0], 0.9 + 0.1 * s.toast, s.toast);
        let r = [1450.0, 960.0, 410.0, 72.0];
        p.shadow(r, 16.0, 40.0, 0.35);
        p.rect(r, 16.0, INK, 1.0);
        p.rect([1474.0, 980.0, 32.0, 32.0], 16.0, GREEN, 1.0);
        p.line(&[[1482.0, 996.0], [1488.0, 1002.0], [1499.0, 990.0]], 3.5, WHITE);
        p.text(1524.0, 987.0, 17.0, TEXT, WHITE, "Relatório criado");
    }
    if s.search > 0.0 {
        p.view = ([0.0; 2], 1.0, 1.0);
        p.rect([0.0, 0.0, 1920.0, 1080.0], 0.0, hex(0x12152E), 0.35 * s.search);
        p.view = ([960.0, 200.0], 0.96 + 0.04 * s.search, s.search);
        search(&mut p, s);
    }
    p.px
}

fn chrome(p: &mut Paint, s: &State) {
    p.gradient([0.0, 0.0, SIDE, 1080.0], 0.0, hex(0x171B3A), hex(0x10132B));
    p.gradient([28.0, 34.0, 44.0, 44.0], 13.0, hex(0xFF7A4D), hex(0xF0412A));
    p.line(&[[42.0, 64.0], [50.0, 50.0], [58.0, 58.0]], 4.0, WHITE);
    p.text(88.0, 46.0, 21.0, BOLD, WHITE, "Farol");
    let on = if s.page > 0.5 { 1 } else { 0 };
    for (i, name) in ["Painel", "Relatórios", "Clientes", "Metas", "Equipe"]
        .iter()
        .enumerate()
    {
        let y = NAV + i as f32 * 68.0;
        if i == on || (i == 1 && s.pressed == Some(0)) {
            p.rect([24.0, y, SIDE - 48.0, 52.0], 13.0, WHITE, 0.13);
            p.rect([24.0, y + 12.0, 5.0, 28.0], 2.5, ORANGE, 1.0);
        }
        let c = if i == on { WHITE } else { hex(0x9AA1C7) };
        let x = 46.0;
        match i {
            0 => {
                for (dx, dy) in [(0.0, 0.0), (12.0, 0.0), (0.0, 12.0), (12.0, 12.0)] {
                    p.rect([x + dx, y + 15.0 + dy, 9.0, 9.0], 2.5, c, 1.0);
                }
            }
            1 => {
                p.border([x, y + 14.0, 19.0, 24.0], 4.0, 2.5, c, 1.0);
                p.line(&[[x + 5.0, y + 22.0], [x + 14.0, y + 22.0]], 2.2, c);
                p.line(&[[x + 5.0, y + 29.0], [x + 11.0, y + 29.0]], 2.2, c);
            }
            2 => {
                p.rect([x + 5.0, y + 14.0, 11.0, 11.0], 5.5, c, 1.0);
                p.rect([x, y + 28.0, 21.0, 10.0], 5.0, c, 1.0);
            }
            3 => {
                p.border([x, y + 15.0, 22.0, 22.0], 11.0, 2.5, c, 1.0);
                p.rect([x + 7.0, y + 22.0, 8.0, 8.0], 4.0, c, 1.0);
            }
            _ => {
                p.rect([x, y + 16.0, 9.0, 9.0], 4.5, c, 1.0);
                p.rect([x + 12.0, y + 16.0, 9.0, 9.0], 4.5, c, 1.0);
                p.rect([x - 1.0, y + 28.0, 24.0, 8.0], 4.0, c, 1.0);
            }
        }
        p.text(88.0, y + 18.0, 16.0, TEXT, c, name);
    }
    p.rect([SIDE, 0.0, 1920.0 - SIDE, 72.0], 0.0, WHITE, 1.0);
    p.rect([SIDE, 71.0, 1920.0 - SIDE, 1.5], 0.0, LINE, 1.0);
    p.rect([SIDE + 40.0, 16.0, 430.0, 40.0], 12.0, hex(0xF1F2F9), 1.0);
    p.border([SIDE + 56.0, 27.0, 15.0, 15.0], 7.5, 2.5, SOFT, 1.0);
    p.line(&[[SIDE + 69.0, 40.0], [SIDE + 74.0, 45.0]], 2.5, SOFT);
    p.text(SIDE + 90.0, 29.0, 13.5, TEXT, SOFT, "Procurar");
    p.gradient([1826.0, 16.0, 40.0, 40.0], 20.0, hex(0xFFC36B), hex(0xFF7A9A));
    p.text(1836.0, 29.0, 14.0, BOLD, WHITE, "MA");
    p.line(
        &[
            [1766.0, 42.0],
            [1766.0, 34.0],
            [1774.0, 26.0],
            [1782.0, 34.0],
            [1782.0, 42.0],
            [1764.0, 42.0],
        ],
        2.5,
        SOFT,
    );
    p.rect([1778.0, 22.0, 10.0, 10.0], 5.0, ORANGE, 1.0);
}
fn card(p: &mut Paint, r: [f32; 4]) {
    p.shadow(r, 20.0, 22.0, 0.07);
    p.rect(r, 20.0, WHITE, 1.0);
}
/// A curve that looks like data and is always the same.
fn wave(seed: f32, x: f32) -> f32 {
    0.5 + 0.22 * (x * 5.1 + seed).sin() + 0.13 * (x * 11.7 + seed * 2.3).sin() + 0.2 * (x - 0.5)
}
fn dashboard(p: &mut Paint) {
    p.text(330.0, 118.0, 30.0, BOLD, INK, "Bom dia, Marina");
    let cards = [
        ("Receita", "48.320", "+12%", GREEN),
        ("Pedidos", "1.274", "+8%", GREEN),
        ("Clientes", "936", "+4%", GREEN),
        ("Trocas", "17", "-3%", ORANGE),
    ];
    for (i, (name, value, change, c)) in cards.iter().enumerate() {
        let x = 330.0 + i as f32 * 390.0;
        card(p, [x, 186.0, 360.0, 180.0]);
        p.text(x + 28.0, 214.0, 14.0, TEXT, SOFT, name);
        p.text(x + 28.0, 252.0, 34.0, BOLD, INK, value);
        p.rect([x + 26.0, 312.0, 76.0, 30.0], 15.0, mix(*c, WHITE, 0.85), 1.0);
        p.text(x + 38.0, 320.0, 13.5, BOLD, *c, change);
        let pts: Vec<[f32; 2]> = (0..=16)
            .map(|k| {
                let u = k as f32 / 16.0;
                [x + 190.0 + u * 142.0, 344.0 - wave(i as f32 * 1.9, u) * 60.0]
            })
            .collect();
        p.line(&pts, 4.0, *c);
    }
    card(p, [330.0, 400.0, 1000.0, 600.0]);
    p.text(362.0, 432.0, 20.0, BOLD, INK, "Vendas por semana");
    for k in 0..5 {
        let y = 520.0 + k as f32 * 100.0;
        p.rect([400.0, y, 890.0, 1.5], 0.0, LINE, 1.0);
        p.text(356.0, y - 6.0, 12.0, TEXT, SOFT, &format!("{}", 40 - k * 10));
    }
    let top = |i: usize| 920.0 - wave(0.6, i as f32 / 60.0) * 380.0;
    for i in 0..60 {
        let x = 410.0 + i as f32 * 14.5;
        // The area under the curve, in strips that fade towards the bottom.
        p.gradient(
            [x, top(i), 15.0, 920.0 - top(i)],
            0.0,
            mix(BLUE, WHITE, 0.62),
            WHITE,
        );
    }
    let pts: Vec<[f32; 2]> = (0..=60).map(|i| [410.0 + i as f32 * 14.5, top(i)]).collect();
    p.line(&pts, 5.0, BLUE);
    p.rect(
        [410.0 + 42.0 * 14.5 - 9.0, top(42) - 9.0, 18.0, 18.0],
        9.0,
        WHITE,
        1.0,
    );
    p.border(
        [410.0 + 42.0 * 14.5 - 9.0, top(42) - 9.0, 18.0, 18.0],
        9.0,
        4.0,
        BLUE,
        1.0,
    );
    for (i, d) in ["seg", "ter", "qua", "qui", "sex"].iter().enumerate() {
        p.text(440.0 + i as f32 * 200.0, 948.0, 13.0, TEXT, SOFT, d);
    }
    card(p, [1360.0, 400.0, 500.0, 600.0]);
    p.text(1392.0, 432.0, 20.0, BOLD, INK, "Canais");
    let mut a = -90.0f32;
    for (share, c) in [(0.44, BLUE), (0.31, ORANGE), (0.25, hex(0xFFC36B))] {
        let to = a + share * 360.0 - 5.0;
        let pts: Vec<[f32; 2]> = (0..=40)
            .map(|k| {
                let (s, c) = (a + (to - a) * k as f32 / 40.0).to_radians().sin_cos();
                [1610.0 + c * 118.0, 640.0 + s * 118.0]
            })
            .collect();
        p.line(&pts, 34.0, c);
        a = to + 5.0;
    }
    p.text(1577.0, 626.0, 30.0, BOLD, INK, "44%");
    for (i, (name, c)) in [("Loja", BLUE), ("Site", ORANGE), ("Feira", hex(0xFFC36B))]
        .iter()
        .enumerate()
    {
        let x = 1410.0 + i as f32 * 145.0;
        p.rect([x, 880.0, 16.0, 16.0], 8.0, *c, 1.0);
        p.text(x + 28.0, 881.0, 14.0, TEXT, INK, name);
    }
}
fn reports(p: &mut Paint, s: &State) {
    p.text(330.0, 136.0, 32.0, BOLD, INK, "Relatórios");
    let down = s.pressed == Some(1);
    p.shadow(NEW_BUTTON, 16.0, 26.0, 0.18);
    p.rect(NEW_BUTTON, 16.0, if down { hex(0xD9401F) } else { ORANGE }, 1.0);
    p.text(1735.0, 151.0, 18.0, BOLD, WHITE, "+ Novo");
    let list = [330.0, 230.0, 1530.0, 790.0];
    card(p, list);
    for (x, name) in [
        (362.0, "Nome"),
        (930.0, "Estado"),
        (1190.0, "Progresso"),
        (1610.0, "Data"),
    ] {
        p.text(x, 256.0, 13.0, TEXT, SOFT, name);
    }
    let rows = [
        ("Fluxo de caixa", "Pronto", GREEN, 1.0, "12 de maio"),
        ("Estoque da loja", "Pronto", GREEN, 1.0, "9 de maio"),
        ("Campanha de abril", "Em curso", BLUE, 0.64, "30 de abril"),
        ("Metas da equipe", "Em curso", BLUE, 0.38, "22 de abril"),
        ("Clientes novos", "Pronto", GREEN, 1.0, "15 de abril"),
        ("Custos fixos", "Parado", hex(0xE39A1D), 0.2, "2 de abril"),
        ("Pesquisa de marca", "Pronto", GREEN, 1.0, "28 de março"),
        ("Folha", "Pronto", GREEN, 1.0, "20 de março"),
    ];
    let new = (s.row > 0.0).then_some(("Vendas do trimestre", "Novo", ORANGE, 0.06, "Agora"));
    let gap = 86.0;
    for (i, (name, state, c, done, date)) in new.iter().chain(&rows).enumerate() {
        let shift = if new.is_some() && i > 0 { s.row - 1.0 } else { 0.0 };
        let y = 296.0 + (i as f32 + shift) * gap - s.scroll;
        if y < 280.0 || y + gap > 1020.0 {
            continue;
        }
        if new.is_some() && i == 0 {
            p.rect([346.0, y, 1498.0, gap - 6.0], 14.0, ORANGE, 0.14 * s.glow);
            if s.row < 0.5 {
                continue;
            }
        }
        p.rect([362.0, y + gap - 4.0, 1466.0, 1.5], 0.0, LINE, 1.0);
        p.rect([362.0, y + 19.0, 42.0, 42.0], 12.0, mix(*c, WHITE, 0.82), 1.0);
        for (k, h) in [10.0, 18.0, 14.0].iter().enumerate() {
            p.rect([373.0 + k as f32 * 8.0, y + 50.0 - h, 5.0, *h], 2.0, *c, 1.0);
        }
        p.text(426.0, y + 32.0, 16.0, TEXT, INK, name);
        p.rect([930.0, y + 24.0, 118.0, 32.0], 16.0, mix(*c, WHITE, 0.86), 1.0);
        p.text(948.0, y + 34.0, 12.5, BOLD, *c, state);
        p.rect([1190.0, y + 36.0, 300.0, 9.0], 4.5, LINE, 1.0);
        p.rect([1190.0, y + 36.0, 300.0 * done, 9.0], 4.5, *c, 1.0);
        p.text(1610.0, y + 33.0, 14.0, TEXT, SOFT, date);
    }
}
fn modal(p: &mut Paint, s: &State) {
    p.shadow(MODAL, 28.0, 90.0, 0.4);
    p.rect(MODAL, 28.0, WHITE, 1.0);
    p.text(660.0, 312.0, 27.0, BOLD, INK, "Novo relatório");
    p.text(660.0, 386.0, 14.0, TEXT, SOFT, "Nome");
    p.rect(FIELD_BOX, 14.0, hex(0xF7F8FD), 1.0);
    if s.focus {
        let r = [
            FIELD_BOX[0] - 4.0,
            FIELD_BOX[1] - 4.0,
            FIELD_BOX[2] + 8.0,
            FIELD_BOX[3] + 8.0,
        ];
        p.border(r, 18.0, 5.0, BLUE, 0.25);
    }
    p.border(FIELD_BOX, 14.0, 2.0, if s.focus { BLUE } else { LINE }, 1.0);
    let typed: String = TYPED.chars().take(s.typed).collect();
    let mut x = 684.0;
    if typed.is_empty() {
        if !s.focus {
            p.text(x, 443.0, 17.0, TEXT, hex(0xB4BAD3), "Como ele se chama");
        }
    } else {
        x += p.text(x, 443.0, 17.0, TEXT, INK, &typed);
    }
    if s.caret {
        p.rect([x + 1.0, 436.0, 2.5, 32.0], 1.0, BLUE, 1.0);
    }
    p.text(660.0, 545.0, 17.0, TEXT, INK, "Envio automático");
    p.text(660.0, 577.0, 13.0, TEXT, SOFT, "Toda segunda, por e-mail");
    p.rect(SWITCH, 20.0, mix(hex(0xCDD2E4), GREEN, s.switch), 1.0);
    let knob = [SWITCH[0] + 5.0 + 34.0 * s.switch, SWITCH[1] + 5.0, 30.0, 30.0];
    p.shadow(knob, 15.0, 8.0, 0.3);
    p.rect(knob, 15.0, WHITE, 1.0);
    p.rect([660.0, 650.0, 600.0, 1.5], 0.0, LINE, 1.0);
    p.border([906.0, 700.0, 164.0, 58.0], 16.0, 2.0, LINE, 1.0);
    p.text(937.0, 720.0, 17.0, TEXT, SOFT, "Cancelar");
    p.rect(
        CREATE,
        16.0,
        if s.pressed == Some(3) {
            hex(0xD9401F)
        } else {
            ORANGE
        },
        1.0,
    );
    p.text(1145.0, 720.0, 17.0, BOLD, WHITE, "Criar");
}
fn search(p: &mut Paint, s: &State) {
    let r = [580.0, 180.0, 760.0, 470.0];
    p.shadow(r, 24.0, 90.0, 0.45);
    p.rect(r, 24.0, WHITE, 1.0);
    p.border([612.0, 212.0, 20.0, 20.0], 10.0, 3.0, SOFT, 1.0);
    p.line(&[[630.0, 230.0], [637.0, 237.0]], 3.0, SOFT);
    let q: String = "vendas".chars().take(s.query).collect();
    let end = 660.0 + p.text(660.0, 215.0, 20.0, TEXT, INK, &q);
    p.rect([end + 1.0, 208.0, 2.5, 32.0], 1.0, BLUE, 1.0);
    p.rect([580.0, 262.0, 760.0, 1.5], 0.0, LINE, 1.0);
    let all = [
        "Vendas do trimestre",
        "Vendas por semana",
        "Metas da equipe",
        "Clientes novos",
    ];
    for (i, name) in all.iter().enumerate().filter(|(i, _)| s.query < 3 || *i < 2) {
        let y = 284.0 + i as f32 * 84.0;
        if i == 0 {
            p.rect([600.0, y, 720.0, 72.0], 14.0, mix(BLUE, WHITE, 0.9), 1.0);
            p.rect([1226.0, y + 20.0, 74.0, 32.0], 9.0, WHITE, 1.0);
            p.text(1240.0, y + 30.0, 12.5, BOLD, BLUE, "Enter");
        }
        p.rect([620.0, y + 16.0, 40.0, 40.0], 11.0, mix(ORANGE, WHITE, 0.82), 1.0);
        p.line(
            &[
                [630.0, y + 44.0],
                [638.0, y + 34.0],
                [644.0, y + 39.0],
                [651.0, y + 28.0],
            ],
            3.0,
            ORANGE,
        );
        p.text(682.0, y + 28.0, 16.0, TEXT, INK, name);
    }
}
fn report(p: &mut Paint, k: f32) {
    p.rect([SIDE, 72.0, 1920.0 - SIDE, 1008.0], 0.0, hex(0xF4F5FB), 1.0);
    p.text(330.0, 136.0, 32.0, BOLD, INK, "Vendas do trimestre");
    card(p, [330.0, 230.0, 1530.0, 770.0]);
    let months = ["Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set"];
    for i in 0..6 {
        p.rect([400.0, 320.0 + i as f32 * 110.0, 1400.0, 1.5], 0.0, LINE, 1.0);
    }
    for (i, m) in months.iter().enumerate() {
        let x = 440.0 + i as f32 * 152.0;
        // One bar after the other.
        let g = ((k * 1.9 - i as f32 * 0.1) / 1.0).clamp(0.0, 1.0);
        let h = 530.0 * wave(2.2, i as f32 / 9.0) * (1.0 - (1.0 - g).powi(3));
        let c = if i == 8 {
            (hex(0xFF7A4D), ORANGE)
        } else {
            (hex(0x7C93FF), BLUE)
        };
        p.gradient([x, 870.0 - h, 84.0, h.max(2.0)], 14.0, c.0, c.1);
        p.text(x + 22.0, 896.0, 14.0, TEXT, SOFT, m);
    }
}
