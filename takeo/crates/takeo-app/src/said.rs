//! What the engine and the systems below it say, in the language of the interface. They speak Portuguese, also to
//! the command line, so in Portuguese there is nothing to do. In English each sentence is found by its fixed words:
//! `{}` is whatever is between them, and is translated too, since errors come inside other errors.

use crate::i18n::{lang, Lang};
use std::fmt::Display;

/// An error or a warning, with its causes, ready to show. What is not known (the system, a service) stays as it is.
pub fn said(e: impl Display) -> String {
    let s = format!("{e:#}");
    match lang() {
        Lang::PtBr => s,
        Lang::En => english(&s).unwrap_or(s),
    }
}

/// The same when it stands alone on the screen. The engine writes to be put inside another sentence.
pub fn sentence(e: impl Display) -> String {
    let s = said(e);
    let mut rest = s.chars();
    let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
    let end = if s.is_empty() || s.ends_with(['.', '!', '?', '…']) {
        ""
    } else {
        "."
    };
    first + rest.as_str() + end
}

fn english(s: &str) -> Option<String> {
    let found = ENGLISH
        .iter()
        .filter_map(|(pt, en)| Some((pt.len(), en, holes(s, pt)?)))
        .max_by_key(|f| f.0);
    if let Some((_, en, holes)) = found {
        let mut out = String::new();
        let mut holes = holes.into_iter();
        for (i, part) in en.split("{}").enumerate() {
            if let Some(h) = holes.next().filter(|_| i > 0) {
                out += &english(h).unwrap_or_else(|| h.into());
            }
            out += part;
        }
        return Some(out);
    }
    // "what was being done: why it failed"
    let (what, why) = s.split_once(": ")?;
    let (a, b) = (english(what), english(why));
    (a.is_some() || b.is_some()).then(|| {
        let or = |x: Option<String>, same: &str| x.unwrap_or_else(|| same.into());
        format!("{}: {}", or(a, what), or(b, why))
    })
}

/// What is in the place of each `{}`, after an empty one for what comes before the first; `None` when the fixed
/// words are not these.
fn holes<'a>(s: &'a str, pattern: &str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split("{}");
    let mut rest = s.strip_prefix(parts.next()?)?;
    let mut out = vec![""];
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let at = match parts.peek() {
            Some(_) => rest.find(part)?,
            None => rest.strip_suffix(part)?.len(),
        };
        out.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    rest.is_empty().then_some(out)
}

#[rustfmt::skip]
const ENGLISH: &[(&str, &str)] = &[
    // ---------------------------------------------------------------------------------- automatic edit
    ("Mais de 75% de um trecho seria removido por falta de fala: nenhum corte automático foi feito nele.", "More than 75% of a stretch would be removed for lack of speech: no automatic cut was made in it."),
    ("O som do microfone não permite distinguir voz de ruído: nenhuma pausa foi cortada.", "In the sound of the microphone, voice cannot be told from noise: no pause was cut."),
    ("O microfone não captou nenhum som: ele podia estar mudo.", "The microphone picked up no sound: it may have been muted."),
    ("O microfone não captou nenhum som em “{}”: ele podia estar mudo.", "The microphone picked up no sound in “{}”: it may have been muted."),
    ("O microfone só captou ruído, nenhuma voz: talvez não fosse o microfone certo.", "The microphone only picked up noise, no voice: it may have been the wrong one."),
    ("O microfone só captou ruído em “{}”, nenhuma voz: talvez não fosse o microfone certo.", "The microphone only picked up noise in “{}”, no voice: it may have been the wrong one."),
    ("O som de “{}” não pôde ser analisado: {}.", "The sound of “{}” could not be analysed: {}."),
    ("O som de “{}” não pôde ser lido: {}.", "The sound of “{}” could not be read: {}."),
    ("A câmera de “{}” não pôde ser centralizada no rosto: {}.", "The camera of “{}” could not be centred on the face: {}."),
    ("{} sugestões da IA não couberam na edição e ficaram de fora.", "{} suggestions of the AI did not fit the edit and were left out."),
    ("A IA não participou da edição: {}.", "The AI took no part in the edit: {}."),
    ("Sem legendas nem destaques animados no que ainda não foi transcrito: o modelo de voz ainda não foi baixado. Baixe-o nas configurações e refaça a edição.", "No captions or animated highlights in what is not transcribed yet: the voice model has not been downloaded yet. Download it in the settings and run the edit again."),
    ("Sem legendas nem destaques animados no que ainda não foi transcrito: a transcrição falhou ({}).", "No captions or animated highlights in what is not transcribed yet: the transcription failed ({})."),
    ("Sem legendas nem destaques animados no que ainda não foi transcrito: a transcrição na nuvem falhou ({}).", "No captions or animated highlights in what is not transcribed yet: the cloud transcription failed ({})."),
    ("o projeto não tem nenhuma gravação para editar", "the project has no recording to edit"),
    // ------------------------------------------------------------------------------------------ edits
    ("não existe: {}", "does not exist: {}"),
    ("valor inválido: {}", "invalid value: {}"),
    ("o corte apagaria o vídeo inteiro", "the cut would remove the whole video"),
    ("intervalo vazio", "empty range"),
    ("intervalo fora do vídeo", "range outside the video"),
    ("não há o que dividir fora do vídeo", "there is nothing to split outside the video"),
    ("não há o que dividir aqui", "there is nothing to split here"),
    ("um cartão não pode ser dividido", "a card cannot be split"),
    ("já existe uma divisão aqui", "there is already a split here"),
    ("essas palavras não estão no vídeo", "those words are not in the video"),
    ("nenhuma palavra escolhida", "no word was chosen"),
    ("o clipe ficaria curto demais", "the clip would be too short"),
    ("um cartão não tem velocidade; mude a duração dele", "a card has no speed; change its duration"),
    ("este clipe não é um cartão", "this clip is not a card"),
    ("identificador já usado por outra coisa", "identifier already used by something else"),
    ("identificador repetido ou inválido: {}", "repeated or invalid identifier: {}"),
    ("começa depois do fim do vídeo", "it starts after the end of the video"),
    ("clipes demais (o limite é {})", "too many clips (the limit is {})"),
    ("cortes demais em um clipe (o limite é {})", "too many cuts in a clip (the limit is {})"),
    ("{} demais (o limite é {})", "{}: too many (the limit is {})"),
    ("{} demais", "{}: too many"),
    ("{} não é um número", "{}: not a number"),
    ("{} fora do intervalo", "{}: out of range"),
    ("{} fora de ordem", "{}: out of order"),
    ("{} com caracteres inválidos ou longo demais", "{}: invalid characters or too long"),
    ("a velocidade precisa ser maior que zero", "the speed must be greater than zero"),
    ("removido ({})", "removed ({})"),
    ("falta o arquivo", "the file is missing"),
    ("caminho de arquivo", "file path"),
    ("retângulo vazio", "empty rectangle"),
    ("retângulo fora do quadro", "rectangle outside the frame"),
    ("área fora do quadro", "area outside the frame"),
    ("recorte inválido", "invalid crop"),
    ("instante depois do fim da gravação", "moment after the end of the recording"),
    ("palavra vazia", "empty word"),
    ("palavras vazias ou depois do fim da gravação", "words that are empty or after the end of the recording"),
    ("nome vazio", "empty name"),
    ("desenho vazio", "empty drawing"),
    ("traços vazios", "empty strokes"),
    ("capítulo sem título", "chapter without a title"),
    ("cartão sem duração", "card without a duration"),
    ("cortes em um cartão", "cuts in a card"),
    ("clipe vazio", "empty clip"),
    ("trecho fora da gravação", "stretch outside the recording"),
    ("cortes fora da gravação", "cuts outside the recording"),
    ("velocidades sobrepostas", "overlapping speeds"),
    ("velocidades fora de ordem ou da gravação", "speeds out of order or outside the recording"),
    ("fundo sem cores", "background without colours"),
    ("linha com menos de dois pontos", "line with fewer than two points"),
    ("quadros-chave fora de ordem", "keyframes out of order"),
    ("tradução sem idioma", "translation without a language"),
    ("legendas vazias", "empty captions"),
    ("etiquetas repetidas ou inválidas", "repeated or invalid tags"),
    ("tradução repetida", "repeated translation"),
    ("duração inválida", "invalid duration"),
    ("versão antiga do documento", "old version of the document"),
    ("projeto sem identificador", "project without an identifier"),
    ("data de criação", "date of creation"),
    // names of things, inside the ones above
    ("clipe {}", "clip {}"),
    ("gravação {}", "recording {}"),
    ("palavra da transcrição", "word of the transcript"),
    ("transcrição da gravação", "transcript of the recording"),
    ("gravação do clipe", "recording of the clip"),
    ("trecho da câmera", "camera stretch"),
    ("trechos da câmera", "camera stretches"),
    ("trecho em tela cheia", "full screen stretch"),
    ("trechos em tela cheia", "full screen stretches"),
    ("música", "music"),
    ("músicas", "music tracks"),
    ("capítulo", "chapter"),
    ("capítulos", "chapters"),
    ("gravações", "recordings"),
    ("gravação", "recording"),
    ("traduções", "translations"),
    ("cortes", "cuts"),
    ("nome", "name"),
    ("posição", "position"),
    ("tamanho", "size"),
    ("tamanho ou quadros por segundo", "size or frames per second"),
    ("atraso do arquivo", "delay of the file"),
    ("tempo", "time"),
    ("duração", "duration"),
    ("inclinação", "tilt"),
    ("saída", "exit"),
    ("traços", "strokes"),
    ("pontos do desenho", "points of the drawing"),
    ("tempo do desenho", "time of the drawing"),
    ("início no arquivo", "start in the file"),
    ("redução na fala", "reduction during speech"),
    ("título", "title"),
    ("subtítulo", "subtitle"),
    ("chapéu", "kicker"),
    ("texto", "text"),
    ("detalhe", "detail"),
    ("ícone desconhecido", "unknown icon"),
    ("descrição", "description"),
    ("tamanho do texto", "text size"),
    ("peso do texto", "text weight"),
    ("número", "number"),
    ("rotação", "rotation"),
    ("traçado", "outline"),
    ("pontos", "points"),
    ("casas decimais", "decimal places"),
    ("quadros-chave", "keyframes"),
    ("instante do quadro-chave", "moment of the keyframe"),
    ("duração da transição", "duration of the transition"),
    ("confiança", "confidence"),
    ("tempo da palavra", "time of the word"),
    ("tempos das palavras", "times of the words"),
    ("legendas", "captions"),
    ("legenda", "caption"),
    ("tempo da legenda", "time of the caption"),
    ("ângulo", "angle"),
    ("velocidade do fundo", "speed of the background"),
    ("margem", "margin"),
    ("sombra", "shadow"),
    ("posição da câmera", "position of the camera"),
    ("tamanho da câmera", "size of the camera"),
    ("margem da câmera", "margin of the camera"),
    ("sombra da câmera", "shadow of the camera"),
    ("borda da câmera", "border of the camera"),
    ("cantos da câmera", "corners of the camera"),
    ("aproximação da câmera", "closeness of the camera"),
    ("rosto na câmera", "face in the camera"),
    ("tamanho do cursor", "size of the pointer"),
    ("suavização", "smoothing"),
    ("balanço", "sway"),
    ("som do clique", "click sound"),
    ("tempo para esconder o cursor", "time to hide the pointer"),
    ("tamanho das teclas", "size of the keys"),
    ("tamanho da legenda", "size of the captions"),
    ("fundo da legenda", "background of the captions"),
    ("linhas da legenda", "lines of the captions"),
    ("idioma da legenda", "language of the captions"),
    ("volume do microfone", "microphone volume"),
    ("volume do sistema", "system volume"),
    ("limite para silenciar", "limit to mute"),
    ("volume final", "final volume"),
    ("nome da marca", "brand name"),
    ("resolução", "resolution"),
    ("quadros por segundo", "frames per second"),
    // ---------------------------------------------------------------------------------------- project
    ("cancelado", "cancelled"),
    ("este projeto foi feito numa versão mais nova do Takeo; atualize o programa para abri-lo", "this project was made with a newer version of Takeo; update the program to open it"),
    ("faltam arquivos do projeto: {}", "files of the project are missing: {}"),
    ("{} e mais {}", "{} and {} more"),
    ("o disco está cheio: libere espaço e tente de novo", "the disk is full: free some space and try again"),
    ("não foi possível criar a pasta {}", "could not create the folder {}"),
    ("não foi possível criar o projeto em {}", "could not create the project in {}"),
    ("não foi possível criar {}", "could not create {}"),
    ("não foi possível copiar {}", "could not copy {}"),
    ("não foi possível ler {}", "could not read {}"),
    ("não foi possível gravar {}", "could not write {}"),
    ("não foi possível salvar o projeto", "could not save the project"),
    ("não foi possível abrir o arquivo", "could not open the file"),
    ("não dá para usar {}", "cannot use {}"),
    ("já existem projetos demais com o nome {}", "there are already too many projects named {}"),
    ("já existem arquivos demais com o nome {}", "there are already too many files named {}"),
    ("{} não é um projeto do Takeo", "{} is not a Takeo project"),
    ("{} não é um arquivo", "{} is not a file"),
    ("{} é uma pasta", "{} is a folder"),
    ("{} não tem imagem", "{} has no picture"),
    ("{} está vazio", "{} is empty"),
    ("{} não tem nenhum quadro.", "{} has no frames."),
    ("o projeto está danificado e não há cópia de segurança", "the project is damaged and there is no backup"),
    ("O projeto estava danificado e foi recuperado da cópia de segurança {}.", "The project was damaged and was recovered from the backup made {}."),
    ("de instantes atrás", "moments ago"),
    ("de {} minutos atrás", "{} minutes ago"),
    ("de {} horas atrás", "{} hours ago"),
    ("de {} dias atrás", "{} days ago"),
    ("O caminho {} saía da pasta do projeto.", "The path {} led out of the folder of the project."),
    ("O fundo é uma paisagem de uma versão mais nova do Takeo: atualize o programa para vê-la.", "The background is a landscape from a newer version of Takeo: update the program to see it."),
    ("Arquivo não encontrado: {}", "File not found: {}"),
    ("arquivo não encontrado: {}", "file not found: {}"),
    ("nome de arquivo inválido: {}", "invalid file name: {}"),
    ("nome de arquivo inválido", "invalid file name"),
    ("Os movimentos do mouse de “{}” não puderam ser lidos: {}", "The mouse movements of “{}” could not be read: {}"),
    ("Os movimentos do mouse não puderam ser lidos ({}): {}", "The mouse movements could not be read ({}): {}"),
    ("arquivo grande demais", "file too large"),
    ("arquivo danificado", "damaged file"),
    ("arquivo curto demais", "file too short"),
    ("o documento não diz a versão", "the document does not say its version"),
    ("a gravação da tela não pode ser lida", "the recording of the screen cannot be read"),
    ("a gravação da tela não tem imagem", "the recording of the screen has no picture"),
    ("a gravação está vazia", "the recording is empty"),
    ("nenhum vídeo", "no video"),
    // ----------------------------------------------------------------------------- export and preview
    ("erro interno na exportação", "internal error in the export"),
    ("a exportação não terminou", "the export did not finish"),
    ("o vídeo exportado apagaria {}, que o projeto usa", "the exported video would overwrite {}, which the project uses"),
    ("o projeto está vazio: não há o que exportar", "the project is empty: there is nothing to export"),
    ("destino inválido", "invalid destination"),
    ("saíram {} quadros de {}", "{} frames came out of {}"),
    ("As legendas não foram gravadas: {}", "The captions were not written: {}"),
    ("Já havia legendas em {}: elas agora estão em {}.", "There were already captions in {}: they are now in {}."),
    ("Sem placa de vídeo compatível: a imagem está sendo montada pelo processador ({}), bem mais devagar.", "No compatible graphics card: the picture is being made by the processor ({}), much more slowly."),
    ("quadro a mais na placa de vídeo", "one frame too many in the graphics card"),
    ("falta o primeiro quadro", "the first frame is missing"),
    ("Este computador não grava o formato pedido em {}x{}; o vídeo saiu em {}.", "This computer does not write the requested format in {}x{}; the video came out in {}."),
    ("não foi possível abrir o codificador de vídeo", "could not open the video encoder"),
    ("Sem os movimentos do mouse: falta {}", "Without the mouse movements: {} is missing"),
    ("Som deixado de fora: {}", "Sound left out: {}"),
    ("Não foi possível ler {}: {}", "Could not read {}: {}"),
    ("Não foi possível preparar o som: {}", "Could not prepare the sound: {}"),
    ("Não foi possível medir o volume: {}", "Could not measure the volume: {}"),
    ("nenhuma saída de som", "no sound output"),
    ("saída de som sem canais", "sound output without channels"),
    ("formato de som não suportado: {}", "sound format not supported: {}"),
    ("não há outro", "there is no other"),
    // ----------------------------------------------------------------------------------- graphics card
    ("nenhuma placa de vídeo compatível: {}", "no compatible graphics card: {}"),
    ("nenhum adaptador encontrado", "no adapter was found"),
    ("adaptador de vídeo", "video adapter"),
    ("a placa de vídeo não respondeu: {}", "the graphics card did not answer: {}"),
    ("a placa de vídeo parou de responder", "the graphics card stopped answering"),
    ("a memória da placa de vídeo acabou", "the graphics card ran out of memory"),
    ("erro da placa de vídeo: {}", "error of the graphics card: {}"),
    ("nada foi desenhado", "nothing was drawn"),
    ("o vídeo precisa de largura e altura pares, não {}×{}", "the video needs an even width and height, not {}×{}"),
    ("tamanho de imagem inválido para esta placa: {}×{}", "invalid picture size for this card: {}×{}"),
    ("imagem não desenhada: {}", "picture not drawn: {}"),
    ("quadro de vídeo inválido", "invalid video frame"),
    ("grupos aninhados demais; um deles não foi desenhado", "too many nested groups; one of them was not drawn"),
    ("grupo inclinado demais; não foi desenhado", "group tilted too far; it was not drawn"),
    ("grupo grande demais para a placa de vídeo", "group too large for the graphics card"),
    // ----------------------------------------------------------------------------------- video and sound
    ("formato não suportado: {}", "format not supported: {}"),
    ("nenhum codec disponível: {}", "no codec available: {}"),
    ("o arquivo não tem áudio", "the file has no sound"),
    ("o arquivo não tem vídeo", "the file has no video"),
    ("o arquivo não tem vídeo nem áudio", "the file has neither video nor sound"),
    ("o arquivo não tem nenhum quadro", "the file has no frames"),
    ("o vídeo está vazio", "the video is empty"),
    ("o vídeo não tem nenhum quadro", "the video has no frames"),
    ("arquivo de áudio corrompido", "corrupted sound file"),
    ("áudio", "sound"),
    ("sem áudio", "no sound"),
    ("codec de áudio desconhecido", "unknown audio codec"),
    ("medidor de volume", "volume meter"),
    ("imagem de {}x{}", "picture of {}x{}"),
    ("quadro de vídeo incompleto", "incomplete video frame"),
    ("TAKEO_FFMPEG aponta para {}, que não existe", "TAKEO_FFMPEG points to {}, which does not exist"),
    ("o ffmpeg não está instalado", "ffmpeg is not installed"),
    ("o ffprobe não está instalado", "ffprobe is not installed"),
    ("não foi possível iniciar o ffmpeg: {}", "could not start ffmpeg: {}"),
    ("já finalizado", "already finished"),
    ("sem saída", "no output"),
    ("quadro sem horário", "frame without a time"),
    ("não foi possível decodificar o vídeo", "could not decode the video"),
    ("não foi possível decodificar o áudio", "could not decode the sound"),
    ("o ffmpeg instalado não grava {} em {}x{}", "the installed ffmpeg does not write {} in {}x{}"),
    ("quadro de {}x{} num vídeo de {}x{}", "frame of {}x{} in a video of {}x{}"),
    ("o vídeo é gravado em BT.709 com faixa limitada", "the video is written in BT.709 with limited range"),
    ("salto de {} quadros no tempo do vídeo", "jump of {} frames in the time of the video"),
    ("este vídeo foi criado sem áudio", "this video was created without sound"),
    ("nenhum quadro para gravar", "no frames to write"),
    ("nenhum quadro para exportar", "no frames to export"),
    ("nenhum quadro para o GIF", "no frames for the GIF"),
    ("nenhum quadro no arquivo", "no frames in the file"),
    ("quadro de tamanho errado no GIF", "frame of the wrong size in the GIF"),
    ("quadro de tamanho errado", "frame of the wrong size"),
    ("GIF já finalizado", "GIF already finished"),
    ("não foi possível gravar o vídeo", "could not write the video"),
    ("não foi possível gravar o vídeo (estado {})", "could not write the video (state {})"),
    ("não foi possível gravar o vídeo: {}", "could not write the video: {}"),
    ("não foi possível gravar o áudio", "could not write the sound"),
    ("não foi possível juntar áudio e vídeo", "could not join sound and video"),
    ("não foi possível concluir o arquivo: {}", "could not finish the file: {}"),
    ("tamanho de vídeo {}x{} (precisa ser par)", "video size {}x{} (it must be even)"),
    ("tamanho de vídeo inválido", "invalid video size"),
    ("tamanho inválido", "invalid size"),
    ("vídeo de {}x{} a {} quadros/s e {} bit/s", "video of {}x{} at {} frames/s and {} bit/s"),
    ("vídeo de {}x{} a {} fps", "video of {}x{} at {} fps"),
    ("vídeo sem dimensões", "video without dimensions"),
    ("vídeo sem nenhum quadro", "video without frames"),
    ("a leitura do vídeo não começou", "reading the video did not begin"),
    ("a leitura do vídeo falhou", "reading the video failed"),
    ("arquivo sem vídeo", "file without video"),
    ("arquivo sem áudio", "file without sound"),
    ("arquivo sem trilha de áudio", "file without a sound track"),
    ("arquivo criado sem trilha de áudio", "file created without a sound track"),
    ("codec de vídeo sem decodificador neste Mac", "video codec without a decoder on this Mac"),
    ("áudio com mais de 12 horas", "sound longer than 12 hours"),
    ("áudio estéreo com número ímpar de amostras", "stereo sound with an odd number of samples"),
    ("a exportação parou: {} (som {} em {} ms, faltam {} ms; imagem {} em {} ms, faltam {} quadros)", "the export stopped: {} (sound {} at {} ms, {} ms missing; picture {} at {} ms, {} frames missing)"),
    ("o som ficou mais de dois segundos atrás da imagem", "the sound fell more than two seconds behind the picture"),
    ("o codificador não responde", "the encoder does not answer"),
    ("quadro em {}", "frame in {}"),
    ("quadro fora de ordem: {} µs", "frame out of order: {} µs"),
    ("quadro fora de hora", "frame out of time"),
    ("quadro sem dados", "frame without data"),
    ("quadro sem memória", "no memory for the frame"),
    ("quadro menor do que as suas dimensões", "frame smaller than its dimensions"),
    ("quadro incompleto", "incomplete frame"),
    ("quadros de vídeo fora de ordem", "video frames out of order"),
    ("quadro com linhas em ordem desconhecida", "frame with its lines in an unknown order"),
    ("formato de pixel inesperado", "unexpected pixel format"),
    ("{} neste Mac", "{} on this Mac"),
    ("o gravador recusou a trilha", "the writer refused the track"),
    ("o arquivo não terminou de ser gravado", "the file was not completely written"),
    ("assinatura ausente", "signature missing"),
    ("cabeçalho cortado", "truncated header"),
    ("codificação não suportada", "encoding not supported"),
    ("sem formato", "no format"),
    ("sem dados", "no data"),
    ("curto demais", "too short"),
    ("sem adaptador de vídeo", "no video adapter"),
    ("sem texturas", "no textures"),
    ("textura", "texture"),
    ("textura sem memória", "no memory for the texture"),
    ("amostra sem textura", "sample without a texture"),
    ("amostra grande demais", "sample too large"),
    ("amostras demais", "too many samples"),
    ("o adaptador não tem processador de vídeo", "the adapter has no video processor"),
    ("o processador de vídeo não converte para NV12", "the video processor does not convert to NV12"),
    ("nenhum decodificador", "no decoder"),
    ("não há decodificador para este vídeo", "there is no decoder for this video"),
    ("não há decodificador para este áudio", "there is no decoder for this sound"),
    ("erro ao ler o vídeo", "error reading the video"),
    ("erro ao ler o áudio", "error reading the sound"),
    ("erro ao posicionar o vídeo", "error seeking in the video"),
    ("o arquivo de vídeo está danificado", "the video file is damaged"),
    ("o arquivo de áudio está danificado", "the sound file is damaged"),
    ("o decodificador não devolve imagens", "the decoder returns no pictures"),
    ("o decodificador não devolve áudio", "the decoder returns no sound"),
    ("a textura do decodificador não é NV12", "the texture of the decoder is not NV12"),
    ("o áudio muda de frequência no meio do arquivo", "the sample rate of the sound changes in the middle of the file"),
    ("formato de áudio inesperado", "unexpected audio format"),
    ("formato de áudio inválido", "invalid audio format"),
    ("o áudio tem tempos inválidos", "the sound has invalid times"),
    ("não há memória para o áudio", "there is no memory for the sound"),
    ("o vídeo já foi encerrado", "the video was already finished"),
    ("tamanho de caixa inválido", "invalid box size"),
    ("índice grande demais", "index too large"),
    ("escala de tempo zero", "time scale of zero"),
    ("fragmento incompleto", "incomplete fragment"),
    ("resposta vazia", "empty answer"),
    ("buffer de mídia vazio", "empty media buffer"),
    ("nenhum codificador H.264", "no H.264 encoder"),
    ("este computador não tem codificador HEVC", "this computer has no HEVC encoder"),
    ("o codificador de vídeo parou de responder", "the video encoder stopped answering"),
    ("o codificador da placa de vídeo parou de responder; na próxima vez será usado o codificador por software", "the encoder of the graphics card stopped answering; the software encoder will be used next time"),
    ("Finalize interrompido", "Finalize interrupted"),
    ("teste do codificador", "test of the encoder"),
    ("o codificador não devolve as texturas", "the encoder does not give the textures back"),
    ("AddStream(vídeo)", "AddStream(video)"),
    ("WriteSample(vídeo)", "WriteSample(video)"),
    ("WriteSample(áudio)", "WriteSample(audio)"),
    ("GetCurrentMediaType(áudio)", "GetCurrentMediaType(audio)"),
    // -------------------------------------------------------------------------------------- recording
    ("a gravação do áudio foi interrompida", "the recording of the sound was interrupted"),
    ("nenhuma imagem foi gravada", "no picture was recorded"),
    ("som do computador", "computer sound"),
    ("som do computador: {}", "computer sound: {}"),
    ("o som do computador", "the computer sound"),
    ("o som do microfone", "the sound of the microphone"),
    ("{} não está sendo guardado: {}", "{} is not being kept: {}"),
    ("o microfone", "the microphone"),
    ("câmera", "camera"),
    ("microfone", "microphone"),
    ("permissão necessária: {}", "permission needed: {}"),
    ("a janela ou o monitor escolhido não existe mais", "the chosen window or display no longer exists"),
    ("dispositivo indisponível: {}", "device unavailable: {}"),
    ("área de gravação vazia", "empty recording area"),
    ("no Linux a câmera não é gravada", "on Linux the camera is not recorded"),
    ("DISPLAY não definido", "DISPLAY is not set"),
    ("ffmpeg terminou: {}", "ffmpeg ended: {}"),
    ("nenhuma imagem em 10 s", "no picture in 10 s"),
    ("ffmpeg não conseguiu retirar as pausas", "ffmpeg could not take out the pauses"),
    ("formato de tela não suportado", "screen format not supported"),
    ("o dispositivo não está conectado", "the device is not connected"),
    ("não é um dispositivo desse tipo", "it is not a device of that kind"),
    ("o sistema recusou o dispositivo", "the system refused the device"),
    ("não começou a funcionar; talvez outro programa esteja usando", "it did not start working; perhaps another program is using it"),
    ("a câmera foi desconectada", "the camera was disconnected"),
    ("o microfone foi desconectado", "the microphone was disconnected"),
    ("o sistema não respondeu ({})", "the system did not answer ({})"),
    ("a câmera ainda não enviou nenhuma imagem", "the camera has not sent any picture yet"),
    ("sem a permissão de Monitoramento de Entrada, atalhos e rolagem não são gravados", "without the Input Monitoring permission, shortcuts and scrolling are not recorded"),
    ("a janela não mostrou nenhuma imagem; ela está minimizada?", "the window showed no picture; is it minimised?"),
    ("nenhuma imagem da tela em 10 s", "no picture of the screen in 10 s"),
    ("a janela gravada foi fechada", "the recorded window was closed"),
    ("o microfone usa um formato de áudio desconhecido", "the microphone uses an unknown audio format"),
    ("o som do computador usa um formato de áudio desconhecido", "the computer sound uses an unknown audio format"),
    ("o sistema não listou as telas", "the system did not list the displays"),
    ("lista de telas", "list of displays"),
    ("imagem vazia", "empty picture"),
    ("o sistema não devolveu a imagem", "the system did not return the picture"),
    ("captura indisponível neste macOS", "capture is not available on this macOS"),
    ("o som do computador parou de ser gravado", "the computer sound stopped being recorded"),
    ("a gravação foi encerrada pela barra de menus", "the recording was ended from the menu bar"),
    ("o sistema encerrou a gravação", "the system ended the recording"),
    ("a captura parou: {}", "the capture stopped: {}"),
    ("início da captura", "start of the capture"),
    ("fim da captura", "end of the capture"),
    ("nenhum microfone", "no microphone"),
    ("microfone não encontrado", "microphone not found"),
    ("o áudio não responde", "the sound does not answer"),
    ("{} foi desconectado durante a gravação", "{} was disconnected during the recording"),
    ("câmera não encontrada", "camera not found"),
    ("a câmera não abriu; talvez outro programa a esteja usando", "the camera did not open; perhaps another program is using it"),
    // On Windows a code comes after it, with words of the system.
    ("{} (0x{})", "{} (0x{})"),
    ("a câmera não tem um formato conhecido", "the camera has no known format"),
    ("a câmera parou", "the camera stopped"),
    ("{} não ligou: {}", "{} did not turn on: {}"),
    ("a câmera", "the camera"),
    ("o sistema não deu permissão", "the system did not give permission"),
    ("a câmera não envia imagens", "the camera sends no pictures"),
    ("a imagem da câmera não pode ser gravada", "the picture of the camera cannot be recorded"),
    ("a câmera parou durante a gravação", "the camera stopped during the recording"),
    ("a gravação da câmera foi interrompida", "the recording of the camera was interrupted"),
    ("o vídeo da câmera pode estar incompleto", "the video of the camera may be incomplete"),
    ("a leitura do mouse não respondeu", "reading the mouse did not answer"),
    ("a janela está minimizada", "the window is minimised"),
    ("a janela está minimizada ou vazia", "the window is minimised or empty"),
    ("a janela está minimizada ou não responde", "the window is minimised or does not answer"),
    ("esta versão do Windows não consegue esconder o próprio gravador do vídeo", "this version of Windows cannot hide the recorder itself from the video"),
    ("esta versão do Windows grava o ponteiro do mouse junto com a imagem", "this version of Windows records the mouse pointer together with the picture"),
    ("o som do computador não está disponível e não será gravado", "the computer sound is not available and will not be recorded"),
    ("os movimentos do mouse não serão gravados", "the mouse movements will not be recorded"),
    ("nenhuma imagem chegou da tela", "no picture came from the screen"),
    ("a gravação da tela não pôde ser encerrada", "the recording of the screen could not be ended"),
    ("o fim da gravação da tela pode estar incompleto", "the end of the recording of the screen may be incomplete"),
    ("não foi possível continuar gravando o vídeo: {}", "could not go on recording the video: {}"),
    ("a captura da tela parou: {}", "the capture of the screen stopped: {}"),
    ("o monitor gravado foi desconectado", "the recorded display was disconnected"),
    ("a gravação do vídeo parou", "the recording of the video stopped"),
    ("a captura de tela do Windows não está disponível", "the screen capture of Windows is not available"),
    ("monitor girado", "rotated display"),
    ("o monitor não pertence a nenhum adaptador", "the display belongs to no adapter"),
    ("a placa de vídeo foi reiniciada", "the graphics card was restarted"),
    ("nenhum monitor encontrado", "no display was found"),
    ("sem memória para a miniatura", "no memory for the thumbnail"),
    ("a janela não pôde ser desenhada", "the window could not be drawn"),
    ("a tela não pôde ser lida", "the screen could not be read"),
    // ------------------------------------------------------------------------------------ voice models
    ("modelo de voz não instalado: {}", "voice model not installed: {}"),
    ("download falhou: {}", "the download failed: {}"),
    ("este arquivo já está sendo baixado em outra janela", "this file is already being downloaded in another window"),
    ("espaço insuficiente em disco: são necessários {} MB livres e há {} MB", "not enough space on the disk: {} MB free are needed and there are {} MB"),
    ("o servidor respondeu com outro arquivo", "the server answered with another file"),
    ("o servidor enviou um arquivo maior que o esperado", "the server sent a larger file than expected"),
    ("o servidor recusou a continuação", "the server refused to continue"),
    ("o servidor recusou o pedido ({})", "the server refused the request ({})"),
    ("a conexão falhou", "the connection failed"),
    ("a conexão foi interrompida", "the connection was interrupted"),
    ("a parte já baixada estava corrompida", "the part already downloaded was corrupted"),
    ("o arquivo chegou corrompido", "the file arrived corrupted"),
    ("servidor indisponível ({})", "server unavailable ({})"),
    ("a conexão falhou; confira a internet", "the connection failed; check the internet"),
    ("tempo esgotado", "timed out"),
    ("o proxy da rede recusou a conexão", "the proxy of the network refused the connection"),
    // ------------------------------------------------------------------------------------ new versions
    ("Esta cópia do Takeo não foi instalada. Baixe o instalador e abra o Takeo que ele instala.", "This copy of Takeo was not installed. Download the installer and open the Takeo that it installs."),
    ("O Takeo está aberto de dentro do instalador. Arraste-o para a pasta Aplicativos e abra por lá.", "Takeo is open from inside the installer. Drag it to the Applications folder and open it from there."),
    ("O Takeo ainda não está na pasta Aplicativos. Arraste-o para lá e abra de novo.", "Takeo is not in the Applications folder yet. Drag it there and open it again."),
    ("O Takeo não tem permissão para mudar {}. Baixe o instalador e instale a versão nova.", "Takeo is not allowed to change {}. Download the installer and install the new version."),
    ("Esta versão é antiga demais para se atualizar sozinha. Baixe o instalador.", "This version is too old to update itself. Download the installer."),
    ("a lista de versões veio com erro", "the list of versions came with an error"),
    ("a assinatura do arquivo não confere", "the signature of the file does not match"),
    ("a versão nova não funciona neste computador: {}", "the new version does not work on this computer: {}"),
    ("a versão nova fechou antes de mostrar a janela", "the new version closed before it showed its window"),
    // ------------------------------------------------------------------------------------ voice models
    ("falta de memória ({})", "out of memory ({})"),
    ("não foi possível ler o áudio ({})", "could not read the sound ({})"),
    ("pasta temporária com nome inválido", "temporary folder with an invalid name"),
    ("detector de voz", "voice detector"),
    ("o detector de voz não respondeu", "the voice detector did not answer"),
    ("a transcrição falhou ({})", "the transcription failed ({})"),
    ("o arquivo do modelo de voz está danificado; remova-o e baixe de novo", "the file of the voice model is damaged; remove it and download it again"),
    ("não foi possível abrir o modelo de voz ({}); se continuar, remova-o e baixe de novo", "could not open the voice model ({}); if it goes on, remove it and download it again"),
    ("a detecção do idioma falhou ({})", "detecting the language failed ({})"),
    ("idioma desconhecido", "unknown language"),
    ("este programa não chamou takeo_speech::worker_main ao iniciar", "this program did not call takeo_speech::worker_main when it started"),
    ("o processador deste computador não tem as instruções AVX2 que a transcrição local exige; use a transcrição por serviço de IA", "the processor of this computer lacks the AVX2 instructions that local transcription needs; use the transcription of an AI service"),
    ("o caminho do modelo de voz tem caracteres inválidos", "the path of the voice model has invalid characters"),
    ("o processo de transcrição não respondeu", "the transcription process did not answer"),
    ("a transcrição parou de responder", "the transcription stopped answering"),
    ("a transcrição foi interrompida por uma falha interna ({})", "the transcription was interrupted by an internal failure ({})"),
    // -------------------------------------------------------------------------------------- AI services
    ("chave de API ausente", "API key missing"),
    ("chave de API recusada", "API key refused"),
    ("sem saldo ou limite atingido: {}", "no credit left or limit reached: {}"),
    ("sem conexão: {}", "no connection: {}"),
    ("o modelo recusou o pedido", "the model refused the request"),
    ("resposta inesperada: {}", "unexpected answer: {}"),
    ("{} não oferece este recurso", "{} does not offer this"),
    ("Servidor compatível com OpenAI", "OpenAI-compatible server"),
    ("escreva o que quer mudar", "write what you want to change"),
    ("a resposta foi cortada; tente um pedido menor", "the answer was cut off; try a smaller request"),
    ("a resposta foi cortada no limite de tamanho", "the answer was cut off at the size limit"),
    ("a resposta foi interrompida", "the answer was interrupted"),
    ("a resposta não seguiu o formato pedido", "the answer did not follow the requested format"),
    ("a resposta não contém JSON válido", "the answer has no valid JSON"),
    ("(vazia)", "(empty)"),
    ("escolha um modelo nas configurações", "choose a model in the settings"),
    ("fim desconhecido: {}", "unknown end: {}"),
    ("blocos fora de ordem", "blocks out of order"),
    ("trecho sem bloco", "piece without a block"),
    ("formato inesperado", "unexpected format"),
    ("o serviço interrompeu a resposta: {}", "the service interrupted the answer: {}"),
    ("Não há fala transcrita para a IA trabalhar.", "There is no transcribed speech for the AI to work on."),
    ("o plano de edição veio sem a lista de edições", "the edit plan came without the list of edits"),
    ("não foi possível chegar ao serviço; confira a internet", "the service could not be reached; check the internet"),
    ("o proxy recusou a conexão", "the proxy refused the connection"),
    ("modelo ou endereço não encontrado: {}", "model or address not found: {}"),
    ("o servidor redirecionou o pedido; confira o endereço", "the server redirected the request; check the address"),
    ("serviço indisponível ({}): {}", "service unavailable ({}): {}"),
    ("descreva a animação", "describe the animation"),
    ("a animação veio vazia ou inválida", "the animation came empty or invalid"),
    ("endereço do servidor inválido: {}", "invalid server address: {}"),
    ("está vazio", "it is empty"),
    ("não é um endereço", "it is not an address"),
    ("comece com https://", "start with https://"),
    ("não coloque usuário ou senha nele", "do not put a user or a password in it"),
    ("retire tudo a partir de \"?\"", "remove everything from \"?\" on"),
    ("use https:// (http só vale para este computador ou a rede local)", "use https:// (http is only for this computer or the local network)"),
    ("a transcrição veio sem os tempos", "the transcript came without the times"),
    ("o projeto ainda não tem transcrição para resumir", "the project has no transcript to summarise yet"),
    ("o título veio vazio", "the title came empty"),
    ("escolha o idioma da tradução", "choose the language of the translation"),
    ("a tradução deixou {} legendas de fora", "the translation left {} captions out"),
    ("\n\n(A resposta foi interrompida; confira se falta alguma edição.)", "\n\n(The answer was interrupted; check whether an edit is missing.)"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn what_stands_alone_is_a_whole_sentence() {
        let _turn = crate::fake::speak(Lang::En);
        assert_eq!(
            sentence("o som do computador não está disponível e não será gravado"),
            "The computer sound is not available and will not be recorded."
        );
        assert_eq!(sentence("Is it on?"), "Is it on?");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn an_error_is_translated_with_its_causes() {
        let en = |s: &str| english(s).unwrap_or_else(|| s.into());
        assert_eq!(
            en("não foi possível ler /x/a.mp4: formato não suportado: codec de áudio desconhecido"),
            "could not read /x/a.mp4: format not supported: unknown audio codec"
        );
        assert_eq!(
            en("Sem legendas nem destaques animados no que ainda não foi transcrito: a transcrição falhou (falta de memória (code 12))."),
            "No captions or animated highlights in what is not transcribed yet: the transcription failed (out of memory (code 12))."
        );
        assert_eq!(
            en("valor inválido: gravação take-1: tamanho do texto fora do intervalo"),
            "invalid value: recording take-1: text size: out of range"
        );
        assert_eq!(
            en("quadro de 2x3 num vídeo de 640x480"),
            "frame of 2x3 in a video of 640x480"
        );
        // What was asked for in the middle of a recording.
        for (pt, name) in [
            ("a câmera", "the camera"),
            ("o microfone", "the microphone"),
            ("o som do computador", "the computer sound"),
        ] {
            assert_eq!(
                en(&format!("{pt} não ligou: o dispositivo não está conectado")),
                format!("{name} did not turn on: the device is not connected")
            );
        }
        // With the code and the words of Windows at the end.
        assert_eq!(
            en("a câmera não ligou: a câmera não abriu; talvez outro programa a esteja usando (0xC00D3704 In use.)"),
            "the camera did not turn on: the camera did not open; perhaps another program is using it (0xC00D3704 In use.)"
        );
        // The system and the services speak for themselves.
        assert_eq!(
            en("sem conexão: No route to host"),
            "no connection: No route to host"
        );
        assert_eq!(
            en("No space left on device (os error 28)"),
            "No space left on device (os error 28)"
        );
    }

    #[test]
    fn both_sides_have_the_same_places() {
        for (pt, en) in ENGLISH {
            assert_eq!(pt.matches("{}").count(), en.matches("{}").count(), "{pt}");
            assert_eq!(ENGLISH.iter().filter(|x| x.0 == *pt).count(), 1, "{pt}");
        }
    }

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    /// The texts between quotes, with `{}` for whatever is filled in, up to the tests of the file.
    fn texts(code: &str) -> Vec<String> {
        // Git may check the sources out with the line ends of Windows.
        let code = code.replace("\r\n", "\n");
        // Tests that have a file of their own are named at the top, before everything that is said.
        let tests = code
            .match_indices("#[cfg(test)]\nmod ")
            .find(|(at, _)| code[*at..].lines().nth(1).is_some_and(|l| l.ends_with('{')));
        let code = &code[..tests.map_or(code.len(), |(at, _)| at)];
        let mut out = vec![];
        for line in code.replace("\\\n", "\u{1}").lines() {
            let line = line.trim_start();
            if line.starts_with("//") {
                continue;
            }
            let mut c = line.chars().peekable();
            while let Some(x) = c.next() {
                if x == '\'' && c.peek() == Some(&'"') {
                    c.next();
                }
                if x != '"' {
                    continue;
                }
                let (mut s, mut depth) = (String::new(), 0);
                while let Some(x) = c.next() {
                    match x {
                        '"' => break,
                        '\u{1}' => while c.next_if(|c| c.is_whitespace()).is_some() {},
                        '\\' => match c.next() {
                            Some('n') => s.push('\n'),
                            Some(x) => s.push(x),
                            None => {}
                        },
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            s.push_str("{}");
                        }
                        x if depth == 0 => s.push(x),
                        _ => {}
                    }
                }
                out.push(s);
            }
        }
        out
    }

    /// A new message of the engine must also be written here, or half of the people cannot read it.
    #[test]
    fn everything_the_engine_says_is_translated() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        // Names given to what is created, and what has its own translation or is not said to anyone.
        let names = [
            "Sem título",
            "Gravação {}",
            "Gravação da tela",
            "Tela integrada",
            "Câmera {}",
        ];
        let apart = [
            "describe.rs",
            "demo.rs",
            "demo",
            "synth",
            "lexicon.rs",
            "tests.rs",
            "tests",
        ];
        let mut missing = vec![];
        for name in [
            "core", "media", "capture", "render", "speech", "ai", "engine", "fetch", "update",
        ] {
            let mut files = vec![];
            sources(&crates.join(format!("takeo-{name}/src")), &mut files);
            assert!(!files.is_empty());
            for f in files {
                let inside = f.strip_prefix(crates).unwrap();
                if inside.iter().any(|p| apart.iter().any(|a| p == *a)) {
                    continue;
                }
                for s in texts(&std::fs::read_to_string(&f).unwrap()) {
                    let portuguese =
                        s.contains(' ') && s.chars().any(|c| "áéíóúâêôãõçàÁÉÍÓÚÂÊÔÃÕÇÀ".contains(c));
                    // Longer ones are instructions to the models and lists of words, as those with a `|` or with
                    // more than one ` / ` are.
                    let words = s.len() > 160 || s.contains('|') || s.matches(" / ").count() > 1;
                    let known = names.contains(&&*s) || words || english(&s).is_some();
                    if portuguese && !known {
                        missing.push(format!("{}: {s:?}", inside.display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }
}
