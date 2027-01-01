//! What an edit does, in words: for the undo menu and for the list of changes proposed by the assistant.

use super::{clean_line, EditOp};
use crate::model::*;
use crate::time::Us;

/// `1:05`, `0:12,3`, `1:02:03`.
fn time(t: Us) -> String {
    let tenths = (t.max(0) as u64 + 50_000) / 100_000;
    let (s, tenth) = (tenths / 10, tenths % 10);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let mut out = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    };
    if tenth > 0 {
        out += &format!(",{tenth}");
    }
    out
}
/// Up to two decimals, without trailing zeros, decimal comma.
fn number(v: f64) -> String {
    if !v.is_finite() || v.abs() > 1e6 {
        return "?".into();
    }
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}
fn percent(v: f32) -> String {
    format!("{}%", number((v as f64 * 100.0).round()))
}
/// ` “text”`, shortened; nothing when there is no text.
fn quote(s: &str) -> String {
    let s = clean_line(s, 200);
    if s.is_empty() {
        return String::new();
    }
    match s.char_indices().nth(40) {
        Some((i, _)) => format!(" “{}…”", s[..i].trim_end()),
        None => format!(" “{s}”"),
    }
}
/// When something happens. The time of a recording is not the time of the video, so it is told apart.
fn when(s: &Span) -> String {
    match s.anchor {
        Anchor::Timeline => format!(" em {}", time(s.start)),
        _ => format!(" em {} da gravação", time(s.start)),
    }
}
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn on_off(on: bool, what: &str, rest: &str) -> String {
    if on {
        rest.into()
    } else {
        format!("Desativar {what}")
    }
}

/// One short phrase in Portuguese.
pub fn describe(op: &EditOp) -> String {
    match op {
        EditOp::Split { at } => format!("Dividir em {}", time(*at)),
        EditOp::CutRange { start, end } => format!("Cortar de {} a {}", time(*start), time(*end)),
        EditOp::CutWords { words, .. } => format!("Cortar {}", plural(words.len(), "palavra", "palavras")),
        EditOp::RestoreRange { start, end, .. } => {
            format!("Restaurar de {} a {} da gravação", time(*start), time(*end))
        }
        EditOp::DeleteClip { .. } => "Excluir clipe".into(),
        EditOp::MoveClip { to, .. } => format!("Mover clipe para a posição {}", to.saturating_add(1)),
        EditOp::TrimClip { start, end, .. } => {
            format!("Ajustar clipe para {} a {}", time(*start), time(*end))
        }
        EditOp::SetSpeed { speed, .. } => format!("Velocidade do clipe em {}×", number(*speed)),
        EditOp::SpeedRange { start, end, speed } => {
            format!(
                "Velocidade {}× de {} a {}",
                number(*speed),
                time(*start),
                time(*end)
            )
        }
        EditOp::SetClipVolume { volume, .. } => format!("Volume do clipe em {}", percent(*volume)),
        EditOp::SetTransition { transition, .. } => match transition {
            None => "Remover transição".into(),
            Some(t) => format!("Transição: {}", transition_name(t.kind)),
        },
        EditOp::InsertCard { card, .. } => format!("Inserir cartão{}", quote(&card.title)),
        EditOp::UpdateCard { card, .. } => format!("Editar cartão{}", quote(&card.title)),
        EditOp::PutZoom { zoom } => {
            format!("Zoom de {}×{}", number(zoom.scale as f64), when(&zoom.span))
        }
        EditOp::PutOverlay { overlay } => {
            format!("{}{}", overlay_name(&overlay.kind), when(&overlay.span))
        }
        EditOp::PutCameraSpan { span } => format!("{}{}", layout_name(&span.layout), when(&span.span)),
        EditOp::PutFullSpan { span } => format!("Tela cheia{}", when(&span.span)),
        EditOp::PutMusic { track } => {
            // Only the file name: the folders say nothing to the person.
            let file = track.path.rsplit(['/', '\\', ':']).next().unwrap_or("");
            format!("Música{}", quote(file))
        }
        EditOp::PutChapter { chapter } => {
            format!("Capítulo{}{}", quote(&chapter.title), when(&chapter.at))
        }
        EditOp::Remove { .. } => "Remover elemento".into(),
        EditOp::SetWord { text, .. } => format!("Corrigir palavra para{}", quote(text)),
        EditOp::SetTranscript {
            transcript: Some(_), ..
        } => "Atualizar transcrição".into(),
        EditOp::SetTranscript { .. } => "Remover transcrição".into(),
        EditOp::PutTranslation { translation, .. } => {
            format!("Legendas traduzidas{}", quote(&translation.lang))
        }
        EditOp::SetMeta { meta } => format!("Título e descrição{}", quote(&meta.title)),
        EditOp::Rename { name } => format!("Renomear para{}", quote(name)),
        EditOp::SetCanvas { .. } => "Fundo e moldura".into(),
        EditOp::SetCamera { camera } => on_off(camera.enabled, "câmera", "Estilo da câmera"),
        EditOp::SetCursor { cursor } => on_off(cursor.visible, "cursor", "Estilo do cursor"),
        EditOp::SetKeys { keys } => on_off(keys.enabled, "teclas na tela", "Estilo das teclas"),
        EditOp::SetCaptions { captions } => on_off(captions.enabled, "legendas", "Estilo das legendas"),
        EditOp::SetAudio { .. } => "Ajustes de áudio".into(),
        EditOp::SetBrand { brand } => format!("Identidade visual{}", quote(&brand.name)),
        EditOp::SetExport { .. } => "Ajustes de exportação".into(),
        EditOp::SetCrop { .. } => "Recortar gravação".into(),
    }
}
fn transition_name(k: TransitionKind) -> &'static str {
    match k {
        TransitionKind::Crossfade => "dissolver",
        TransitionKind::DipToBlack => "passar pelo preto",
        TransitionKind::SlideLeft => "deslizar para a esquerda",
        TransitionKind::SlideUp => "deslizar para cima",
        TransitionKind::ZoomThrough => "atravessar com zoom",
        TransitionKind::Wipe => "cortina",
    }
}
fn overlay_name(k: &OverlayKind) -> String {
    match k {
        OverlayKind::Text { text, .. } => format!("Texto{}", quote(text)),
        OverlayKind::LowerThird { title, .. } => format!("Tarja{}", quote(title)),
        OverlayKind::Callout { text, .. } => format!("Chamada{}", quote(text)),
        OverlayKind::Arrow { .. } => "Seta".into(),
        OverlayKind::Outline { .. } => "Contorno".into(),
        OverlayKind::Spotlight { .. } => "Holofote".into(),
        OverlayKind::Redact { .. } => "Ocultar área".into(),
        OverlayKind::Image { .. } => "Imagem".into(),
        OverlayKind::Step { number, .. } => format!("Passo {number}"),
        OverlayKind::ProgressBar { .. } => "Barra de progresso".into(),
        OverlayKind::Motion { .. } => "Animação".into(),
        OverlayKind::Ink { .. } => "Desenho".into(),
        OverlayKind::Board { .. } => "Quadro branco".into(),
        OverlayKind::Highlight(h) => format!("Destaque animado{}", quote(&h.text.replace('*', ""))),
    }
}
fn layout_name(l: &CameraLayout) -> &'static str {
    match l {
        CameraLayout::Hidden => "Esconder câmera",
        CameraLayout::Corner { .. } => "Câmera no canto",
        CameraLayout::Free { .. } => "Mover câmera",
        CameraLayout::Full => "Câmera em tela cheia",
        CameraLayout::Split { .. } => "Dividir tela com a câmera",
    }
}
