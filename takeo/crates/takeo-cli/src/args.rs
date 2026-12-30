//! What was typed. Every option takes `--name value` or `--name=value`.

use lexopt::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use takeo_ai::Provider;
use takeo_core::model::Quality;

pub const HELP: &str = "\
Takeo: grava a tela e edita o vídeo sozinho.

Uso: takeo <comando> [opções]

Comandos:
  doctor             Verifica se este computador grava e exporta
  record             Grava a tela, a câmera, o microfone e o som do computador
  edit <arquivo>     Edita sozinho um vídeo ou um projeto
  export <projeto>   Exporta o vídeo pronto
  demo               Cria um projeto de demonstração, sem gravar nada

“takeo <comando> --help” mostra as opções de cada um.
TAKEO_LOG=info mostra o que o programa está fazendo.";

const DOCTOR: &str = "\
Uso: takeo doctor

Mostra a placa de vídeo, os codificadores, as permissões e os dispositivos.
Termina com o código 0 quando dá para gravar e exportar. Falta de placa de vídeo ou de permissão é só um aviso.";

const RECORD: &str = "\
Uso: takeo record [opções]

Grava até Ctrl+C e cria um projeto.

  --display <n>        Monitor, na ordem de “takeo record --list” (padrão: o principal)
  --window <texto>     Janela cujo título ou aplicativo contém o texto
  --camera <nome>      Câmera cujo nome contém o texto (“default” para a primeira)
  --mic <nome>         Microfone cujo nome contém o texto (“default” para o padrão do sistema)
  --system-audio       Grava também o som do computador
  --fps <n>            Quadros por segundo (padrão: 60)
  --duration <s>       Para sozinho depois deste tempo, em segundos
  --name <nome>        Nome do projeto
  --out <pasta>        Onde criar o projeto (padrão: a pasta Takeo nos seus vídeos)
  --project <pasta>    Acrescenta a gravação a um projeto que já existe
  --edit               Edita sozinho ao terminar
  --list               Mostra monitores, janelas, câmeras e microfones";

const EDIT: &str = "\
Uso: takeo edit <vídeo ou projeto> [opções]

Corta pausas e repetições, aproxima onde o mouse age, põe legendas e abertura. Um vídeo vira um projeto novo ao
lado dele.

  --ai <provedor>      Usa também uma IA: anthropic, openai, gemini, groq ou compatible.
                       A chave vem de ANTHROPIC_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY ou GROQ_API_KEY,
                       ou de TAKEO_AI_KEY para qualquer um
  --model <id>         Modelo da IA (padrão: o sugerido para o provedor)
  --base-url <url>     Endereço do servidor, para “compatible”
  --instructions <t>   Pedido para a IA: “mais dinâmico, público iniciante”
  --transcribe <modo>  local (padrão, se houver um modelo instalado), cloud (envia a voz ao provedor da IA) ou off
  --speech-model <id>  Modelo de voz local; baixa se ainda não estiver neste computador
  --lang <código>      Idioma da fala, como pt ou en (padrão: detecta)
  --out <pasta>        Onde criar o projeto, quando a entrada é um vídeo
  --no-captions        Sem legendas
  --no-zoom            Sem zoom automático
  --no-cards           Sem cartão de abertura
  --no-talk-camera     Sem cortar para a câmera em tela cheia enquanto você só fala
  --no-highlights      Sem destaques animados nos pontos principais da fala
  --music              Com música de fundo
  --export <arquivo>   Exporta em seguida
  --overwrite          Substitui o arquivo de --export, se ele já existir";

const EXPORT: &str = "\
Uso: takeo export <projeto> [opções]

  --out <arquivo>      Destino (padrão: o nome do projeto, ao lado dele; com um número, se já houver um
                       arquivo com esse nome)
  --overwrite          Substitui o arquivo de --out, se ele já existir
  --resolution <n>     720, 1080, 1440 ou 2160 (4K): o lado menor do vídeo
  --fps <n>            Quadros por segundo, de 5 a 120
  --quality <q>        draft, standard, high ou max
  --hevc               HEVC (H.265): arquivo menor, abre em menos lugares
  --gif                GIF animado, sem som
  --no-captions        Legendas fora da imagem, em arquivos .srt e .vtt
  --srt                Também grava as legendas em .srt e .vtt
O que não for dito vem das configurações do projeto.";

const DEMO: &str = "\
Uso: takeo demo [opções]

  --out <pasta>        Onde criar o projeto (padrão: a pasta atual)
  --name <nome>        Nome do projeto
  --raw                Deixa a gravação sem editar
  --export <arquivo>   Exporta em seguida
  --overwrite          Substitui o arquivo de --export, se ele já existir";

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help(&'static str),
    Version,
    Doctor,
    List,
    Record(Record),
    Edit(Edit),
    Export(Export),
    Demo(Demo),
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Record {
    pub display: Option<usize>,
    pub window: Option<String>,
    pub camera: Option<String>,
    pub mic: Option<String>,
    pub system_audio: bool,
    pub fps: Option<u32>,
    pub duration: Option<f64>,
    pub name: String,
    pub out: Option<PathBuf>,
    pub project: Option<PathBuf>,
    pub edit: bool,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edit {
    pub input: PathBuf,
    pub ai: Option<Provider>,
    pub model: String,
    pub base_url: String,
    pub instructions: String,
    pub transcribe: Transcribe,
    pub speech_model: Option<String>,
    pub lang: Option<String>,
    pub out: Option<PathBuf>,
    pub no_captions: bool,
    pub no_zoom: bool,
    pub no_cards: bool,
    pub no_talk_camera: bool,
    pub no_highlights: bool,
    pub music: bool,
    pub export: Option<PathBuf>,
    pub overwrite: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Transcribe {
    /// Local when a model is installed, otherwise nothing.
    #[default]
    IfPossible,
    Local,
    Cloud,
    Off,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Export {
    pub project: PathBuf,
    pub out: Option<PathBuf>,
    pub resolution: Option<u32>,
    pub fps: Option<u32>,
    pub quality: Option<Quality>,
    pub hevc: bool,
    pub gif: bool,
    pub no_captions: bool,
    pub srt: bool,
    pub overwrite: bool,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Demo {
    pub out: Option<PathBuf>,
    pub name: String,
    pub raw: bool,
    pub export: Option<PathBuf>,
    pub overwrite: bool,
}

type R<T> = Result<T, String>;

/// lexopt speaks English.
fn say(e: lexopt::Error) -> String {
    use lexopt::Error::*;
    match e {
        MissingValue { option } => format!("falta o valor de {}", option.unwrap_or_default()),
        UnexpectedOption(o) => format!("opção desconhecida: {o}"),
        UnexpectedArgument(a) => format!("sobrou “{}”", a.to_string_lossy()),
        UnexpectedValue { option, .. } => format!("{option} não recebe valor"),
        NonUnicodeValue(_) => "texto inválido".into(),
        e => e.to_string(),
    }
}
fn text(p: &mut lexopt::Parser) -> R<String> {
    p.value()
        .map_err(say)?
        .into_string()
        .map_err(|_| "texto inválido".into())
}
fn path(p: &mut lexopt::Parser) -> R<PathBuf> {
    let v = p.value().map_err(say)?;
    if v.is_empty() {
        return Err("caminho vazio".into());
    }
    Ok(v.into())
}
fn number<T: std::str::FromStr + PartialOrd>(p: &mut lexopt::Parser, name: &str, min: T, max: T) -> R<T> {
    let s = text(p)?;
    s.replace(',', ".")
        .parse()
        .ok()
        .filter(|n| *n >= min && *n <= max)
        .ok_or(format!("valor inválido para {name}: {s}"))
}
fn once<T>(slot: &mut Option<T>, v: OsString, make: impl FnOnce(OsString) -> T) -> R<()> {
    if slot.is_some() {
        return Err(format!("sobrou “{}”", v.to_string_lossy()));
    }
    *slot = Some(make(v));
    Ok(())
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> R<Command> {
    let mut p = lexopt::Parser::from_args(args);
    let p = &mut p;
    let command = match p.next().map_err(say)? {
        None | Some(Short('h') | Long("help" | "ajuda")) => return Ok(Command::Help(HELP)),
        Some(Short('V') | Long("version")) => return Ok(Command::Version),
        Some(Value(v)) => v.to_string_lossy().into_owned(),
        Some(o) => return Err(say(o.unexpected())),
    };
    let help = |t: &'static str| Ok(Command::Help(t));
    match command.as_str() {
        "help" => help(HELP),
        "doctor" => match p.next().map_err(say)? {
            None => Ok(Command::Doctor),
            Some(Short('h') | Long("help")) => help(DOCTOR),
            Some(a) => Err(say(a.unexpected())),
        },
        "record" => {
            let mut c = Record::default();
            while let Some(a) = p.next().map_err(say)? {
                match a {
                    Short('h') | Long("help") => return help(RECORD),
                    Long("list") => return Ok(Command::List),
                    Long("display") => c.display = Some(number(p, "--display", 1, 64)?),
                    Long("window") => c.window = Some(text(p)?),
                    Long("camera") => c.camera = Some(text(p)?),
                    Long("mic") => c.mic = Some(text(p)?),
                    Long("system-audio") => c.system_audio = true,
                    Long("fps") => c.fps = Some(number(p, "--fps", 5, 120)?),
                    Long("duration") => c.duration = Some(number(p, "--duration", 0.1, 86_400.0)?),
                    Long("name") => c.name = text(p)?,
                    Long("out") => c.out = Some(path(p)?),
                    Long("project") => c.project = Some(path(p)?),
                    Long("edit") => c.edit = true,
                    a => return Err(say(a.unexpected())),
                }
            }
            if c.display.is_some() && c.window.is_some() {
                return Err("escolha um monitor ou uma janela, não os dois".into());
            }
            Ok(Command::Record(c))
        }
        "edit" => {
            let mut c = Edit::default();
            let mut input = None;
            while let Some(a) = p.next().map_err(say)? {
                match a {
                    Short('h') | Long("help") => return help(EDIT),
                    Value(v) => once(&mut input, v, PathBuf::from)?,
                    Long("ai") => c.ai = Some(provider(&text(p)?)?),
                    Long("model") => c.model = text(p)?,
                    Long("base-url") => c.base_url = text(p)?,
                    Long("instructions") => c.instructions = text(p)?,
                    Long("transcribe") => {
                        c.transcribe = match text(p)?.as_str() {
                            "local" => Transcribe::Local,
                            "cloud" => Transcribe::Cloud,
                            "off" => Transcribe::Off,
                            o => return Err(format!("--transcribe aceita local, cloud ou off, não {o}")),
                        }
                    }
                    Long("speech-model") => c.speech_model = Some(text(p)?),
                    Long("lang") => c.lang = Some(text(p)?),
                    Long("out") => c.out = Some(path(p)?),
                    Long("no-captions") => c.no_captions = true,
                    Long("no-zoom") => c.no_zoom = true,
                    Long("no-cards") => c.no_cards = true,
                    Long("no-talk-camera") => c.no_talk_camera = true,
                    Long("no-highlights") => c.no_highlights = true,
                    Long("music") => c.music = true,
                    Long("export") => c.export = Some(path(p)?),
                    Long("overwrite") => c.overwrite = true,
                    a => return Err(say(a.unexpected())),
                }
            }
            c.input = input.ok_or("falta o vídeo ou o projeto")?;
            if c.transcribe == Transcribe::Cloud && c.ai.is_none() {
                return Err("--transcribe cloud precisa de --ai openai ou --ai groq".into());
            }
            if c.overwrite && c.export.is_none() {
                return Err("--overwrite precisa de --export".into());
            }
            Ok(Command::Edit(c))
        }
        "export" => {
            let mut c = Export::default();
            let mut project = None;
            while let Some(a) = p.next().map_err(say)? {
                match a {
                    Short('h') | Long("help") => return help(EXPORT),
                    Value(v) => once(&mut project, v, PathBuf::from)?,
                    Long("out") => c.out = Some(path(p)?),
                    Long("resolution") => {
                        c.resolution = match text(p)?.to_lowercase().as_str() {
                            "4k" => Some(2160),
                            r => match r.trim_end_matches('p').parse() {
                                Ok(n @ (720 | 1080 | 1440 | 2160)) => Some(n),
                                _ => {
                                    return Err(format!(
                                        "--resolution aceita 720, 1080, 1440 ou 2160, não {r}"
                                    ))
                                }
                            },
                        }
                    }
                    Long("fps") => c.fps = Some(number(p, "--fps", 5, 120)?),
                    Long("quality") => {
                        c.quality = Some(match text(p)?.as_str() {
                            "draft" => Quality::Draft,
                            "standard" => Quality::Standard,
                            "high" => Quality::High,
                            "max" => Quality::Max,
                            o => {
                                return Err(format!("--quality aceita draft, standard, high ou max, não {o}"))
                            }
                        })
                    }
                    Long("hevc") => c.hevc = true,
                    Long("gif") => c.gif = true,
                    Long("no-captions") => c.no_captions = true,
                    Long("srt") => c.srt = true,
                    Long("overwrite") => c.overwrite = true,
                    a => return Err(say(a.unexpected())),
                }
            }
            if c.gif && c.hevc {
                return Err("escolha --gif ou --hevc, não os dois".into());
            }
            c.project = project.ok_or("falta o projeto")?;
            if c.overwrite && c.out.is_none() {
                return Err("--overwrite precisa de --out".into());
            }
            Ok(Command::Export(c))
        }
        "demo" => {
            let mut c = Demo::default();
            while let Some(a) = p.next().map_err(say)? {
                match a {
                    Short('h') | Long("help") => return help(DEMO),
                    Long("out") => c.out = Some(path(p)?),
                    Long("name") => c.name = text(p)?,
                    Long("raw") => c.raw = true,
                    Long("export") => c.export = Some(path(p)?),
                    Long("overwrite") => c.overwrite = true,
                    a => return Err(say(a.unexpected())),
                }
            }
            if c.overwrite && c.export.is_none() {
                return Err("--overwrite precisa de --export".into());
            }
            Ok(Command::Demo(c))
        }
        c => Err(format!("comando desconhecido: {c}")),
    }
}
fn provider(s: &str) -> R<Provider> {
    Ok(match s.to_lowercase().as_str() {
        "anthropic" | "claude" => Provider::Anthropic,
        "openai" => Provider::OpenAi,
        "gemini" | "google" => Provider::Gemini,
        "groq" => Provider::Groq,
        "compatible" => Provider::Compatible,
        _ => {
            return Err(format!(
                "--ai aceita anthropic, openai, gemini, groq ou compatible, não {s}"
            ))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(s: &str) -> R<Command> {
        parse(s.split_whitespace().map(OsString::from))
    }

    #[test]
    fn export_options() {
        let Ok(Command::Export(e)) = run("export a.takeo --resolution=4k --fps 30 --out b.mp4 --no-captions")
        else {
            panic!()
        };
        assert_eq!(
            (e.project, e.out, e.resolution, e.fps, e.no_captions, e.gif),
            (
                "a.takeo".into(),
                Some("b.mp4".into()),
                Some(2160),
                Some(30),
                true,
                false
            )
        );
        for bad in [
            "export",
            "export a b",
            "export a --resolution 999",
            "export a --fps 0",
            "export a --fps",
            "export a --gif --hevc",
            "export a --overwrite",
            "edit a --overwrite",
            "demo --overwrite",
            "export a --nada",
        ] {
            assert!(run(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn edit_options() {
        let Ok(Command::Edit(e)) = run("edit v.mp4 --ai openai --transcribe cloud --lang pt") else {
            panic!()
        };
        assert_eq!((e.ai, e.transcribe), (Some(Provider::OpenAi), Transcribe::Cloud));
        assert!(!e.no_talk_camera && !e.no_highlights);
        let Ok(Command::Edit(e)) = run("edit v.mp4 --no-talk-camera") else {
            panic!()
        };
        assert!(e.no_talk_camera && !e.no_zoom && !e.no_highlights);
        let Ok(Command::Edit(e)) = run("edit v.mp4 --no-highlights") else {
            panic!()
        };
        assert!(e.no_highlights && !e.no_captions);
        assert!(run("edit v.mp4 --transcribe cloud").is_err());
        assert!(run("edit v.mp4 --ai nenhuma").unwrap_err().contains("aceita"));
    }
    #[test]
    fn errors_and_help_are_in_portuguese() {
        assert_eq!(run("").unwrap(), Command::Help(HELP));
        for c in ["doctor", "record", "edit", "export", "demo"] {
            let Ok(Command::Help(t)) = run(&format!("{c} --help")) else {
                panic!("{c}")
            };
            assert!(t.starts_with(&format!("Uso: takeo {c}")));
            assert!(HELP.contains(c));
        }
        assert_eq!(run("voar").unwrap_err(), "comando desconhecido: voar");
        assert_eq!(run("export a --fps").unwrap_err(), "falta o valor de --fps");
        assert_eq!(run("doctor x").unwrap_err(), "sobrou “x”");
        assert!(run("record --display 1 --window x").is_err());
        assert!(run("record --duration 2,5").is_ok());
    }
}
