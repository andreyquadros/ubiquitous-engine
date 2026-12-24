<p align="center"><img src="assets/brand/wordmark.png" alt="Takeo" width="320"></p>

# Takeo

Gravador de tela que entrega o vídeo pronto. Você grava, e o Takeo corta as pausas, aproxima nos cliques, legenda e
monta o vídeo. Depois é só ajustar o que quiser e exportar. Para macOS 13 ou mais novo (Apple Silicon) e Windows 10/11
(64 bits), escrito em Rust.

> **Em desenvolvimento.** Os instaladores saem do fluxo `Takeo` do GitHub Actions e ainda não são assinados.

## O que faz

- **Grava** tela, janela ou área, câmera, microfone e som do computador, cada um em seu arquivo. O cursor é gravado à
  parte e redesenhado, por isso pode ser suavizado, aumentado e destacado depois.
- **Mostra tudo antes de gravar**: a tela escolhida, a sua imagem na câmera e o volume do microfone e do som do
  computador, com um teste que ouve a sua voz por alguns segundos e a toca de volta, sem guardar nada em arquivo.
- **Fica à vista enquanto grava**: o tempo, os botões de parar, pausar e reiniciar e a sua imagem, em janelas pequenas
  que não aparecem no vídeo.
- **Avisa o que está ficando de fora**: a sua voz, a sua imagem, o som do computador que toca, o microfone mudo, a câmera
  tampada. Quando dá para resolver na hora, o aviso traz o botão. Ele também não aparece no vídeo.
- **Marca a tela enquanto grava**: caneta, marca-texto, setas, formas e quadro branco. Os traços ficam como elementos do
  projeto: dá para apagar, mudar a cor ou mover depois.
- **Edita sozinho**, sem internet e sem chave: cortes de pausas, hesitações e recomeços, zoom nos cliques, zoom que
  segue o mouse, câmera que cresce na saudação, tela cheia durante apresentações, cartão de abertura.
- **Legenda** com reconhecimento de voz no próprio computador, em cinco estilos.
- **Animações**: textos, tarjas, chamadas, setas, destaques, áreas ocultas, cartões, transições e gráficos em movimento.
- **Fundos** para a gravação: paisagens que já vêm no programa, cores ou uma imagem sua.
- **IA com a sua chave** (Anthropic, OpenAI, Gemini, Groq ou servidor compatível): melhora os cortes, cria títulos,
  capítulos e animações, traduz as legendas e edita por conversa.
- **Exporta** até 4K e 60 quadros por segundo com os codificadores de hardware do sistema, em 16:9, 9:16, 1:1 e 4:5,
  ou em GIF.

## Privacidade

- O que você digita nunca é gravado, só atalhos e teclas com nome (como Enter).
- Quando o som do computador fica de fora, o Takeo só mede o volume dele, neste computador, para avisar que algo está
  tocando. Nada desse som é gravado.
- A chave da IA fica no cofre de senhas do sistema, nunca em arquivo.
- Vídeo e imagem não são enviados à IA, só texto. O áudio só sai do computador se você escolher a transcrição na nuvem.
- *In English:* what you type is never recorded, only shortcuts and keys with a name (such as Enter). When the sound of
  the computer is left out, Takeo only measures how loud it is, on this computer, to warn you that something is playing;
  nothing of that sound is recorded. The key of the AI is kept in the password vault of the system, never in a file.
  Video and pictures are not sent to the AI, only text; audio leaves the computer only if you choose to transcribe in the
  cloud.

## Desenvolvimento

```bash
cargo run -p takeo-app        # interface
cargo run -p takeo-cli -- doctor
cargo test --workspace
packaging/macos/bundle.sh     # Takeo.app e DMG
packaging/windows/bundle.ps1  # instalador (PowerShell)
```

| Pacote | O que é |
|---|---|
| `takeo-core` | Documento, linha do tempo, edição automática, legendas, cena: tudo puro e testável |
| `takeo-capture` | Gravação (ScreenCaptureKit, Windows Graphics Capture) |
| `takeo-media` | Codificação e leitura de vídeo e áudio (AVFoundation, Media Foundation) |
| `takeo-render` | Compositor em wgpu, o mesmo na prévia e na exportação |
| `takeo-scenery` | As paisagens que vêm com o Takeo, para o fundo dos vídeos |
| `takeo-speech` | Reconhecimento de voz local |
| `takeo-ai` | Provedores de IA, diretor e assistente |
| `takeo-engine` | Projeto, processo automático, prévia e exportação |
| `takeo-app`, `takeo-cli` | Interface e linha de comando |

O reconhecimento de voz compila o whisper.cpp: precisa de CMake, de um compilador de C++ e da libclang (no Windows,
instale o LLVM), e o `cargo` tem de rodar dentro desta pasta, onde está a configuração em `.cargo/config.toml`.

No Linux o Takeo compila e roda para desenvolvimento, com o `ffmpeg` no lugar dos codificadores do sistema.

## Licença

MIT. As obras de terceiros estão em [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
