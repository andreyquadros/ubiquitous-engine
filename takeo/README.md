<p align="center"><img src="assets/brand/wordmark.png" alt="Takeo" width="320"></p>

# Takeo

Gravador de tela que entrega o vídeo pronto. Você grava, e o Takeo corta as pausas, aproxima nos cliques, legenda e
monta o vídeo. Depois é só ajustar o que quiser e exportar. Para macOS 13 ou mais novo (Apple Silicon) e Windows 10/11
(64 bits), escrito em Rust.

> **Em desenvolvimento.** Os instaladores ainda não têm a assinatura da Apple nem a da Microsoft, e o sistema avisa ao
> abrir.

Baixe para [Mac](https://github.com/andreyquadros/ubiquitous-engine/releases/download/takeo-continuous/Takeo-macos-arm64.dmg)
ou para [Windows](https://github.com/andreyquadros/ubiquitous-engine/releases/download/takeo-continuous/Takeo-windows-x64-setup.exe).
É só na primeira vez: depois o Takeo se atualiza sozinho.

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
  segue o mouse, tela cheia durante apresentações, cartão de abertura.
- **Anima os pontos principais** do que você diz: números que contam até o valor, listas que se montam, antes e depois
  lado a lado e frases curtas que entram palavra por palavra, junto com a sua voz.
- **Mostra você quando você só fala**: depois de alguns segundos sem mexer no mouse nem no teclado, a câmera ocupa o
  vídeo inteiro, com o rosto no centro, e a tela volta antes da próxima ação. Slides, quadro branco, uma página que
  acabou de abrir, um vídeo tocando e frases como “reparem nesse gráfico” deixam a tela à vista.
- **Legenda** com reconhecimento de voz no próprio computador, em cinco estilos.
- **Webcam do seu jeito**: oito estilos prontos, ou o formato (redondo, quadrado, retangular), os cantos, o contorno de
  uma ou duas cores e a sombra que você escolher.
- **Animações**: textos, tarjas, chamadas, setas, holofotes, áreas ocultas, cartões, transições e gráficos em movimento.
- **Fundos** para a gravação: paisagens que já vêm no programa, cores ou uma imagem sua.
- **IA com a sua chave** (Anthropic, OpenAI, Gemini, Groq ou servidor compatível): melhora os cortes, cria títulos,
  capítulos e animações, traduz as legendas e edita por conversa.
- **Exporta** até 4K e 60 quadros por segundo com os codificadores de hardware do sistema, em 16:9, 9:16, 1:1 e 4:5,
  ou em GIF.

## Destaques animados

A edição automática lê a transcrição e escolhe os pontos principais: um resultado, uma mudança de valor, "não é isto, é
aquilo", os passos de alguma coisa, o que você anuncia como importante ou diz com mais força. Cada um vira uma animação
de poucas palavras, no lugar em que esconde menos a imagem. Quando nada acontece na tela, ela pode ocupar o vídeo
inteiro.

- **No editor**, cada destaque é um elemento comum: mude o tipo, o texto, o ícone e a cor, arraste, aumente ou apague.
  Para pôr um à mão, use Adicionar > Destaque. Um destaque que você apagou volta se você clicar em "Edição automática" de
  novo.
- **Para ficar sem eles**, desligue "Destaques animados" na janela da edição automática ou em Configurações, ou use
  `--no-highlights` na linha de comando.
- **Precisam da sua voz em texto** (em Configurações, abra "Legendas e voz", escolha "Neste computador" e baixe um
  modelo) e de uma fala em português, inglês ou espanhol. Com a sua chave, a IA escolhe os pontos em qualquer idioma e
  resume cada um com as próprias palavras. O Takeo confere se os números que ela escreve com algarismos foram ditos; os
  que ela escreve por extenso, como "um terço" ou "milhões", confira você.
- **O que não foi bem ouvido costuma ficar de fora.** Quando a voz vira texto neste computador, o Takeo sabe quanta
  certeza tem de cada palavra e não faz destaque com uma palavra de que duvida. Ele não confere isso nos destaques que a
  IA escolhe nem na voz transcrita na internet: neles, uma palavra mal ouvida pode aparecer. Se aparecerem poucos
  destaques, corrija as palavras erradas da transcrição e clique em "Edição automática" de novo, ou ponha um à mão.
- **Se você corta ou corrige a fala**, o destaque feito com ela acompanha: sai do vídeo quando a frase sai, volta quando
  ela volta, e costuma mudar quando você corrige na transcrição uma palavra que está escrita nele. Depois de corrigir, ou
  de cortar só uma parte da frase, confira o que ele diz. Um destaque que você pôs à mão fica no vídeo, e um que você já
  mudou não muda sozinho: corrija ou apague no editor.
- **Senhas e documentos**: quando você diz uma senha, um código ou o número de um documento, de um cartão ou de um
  telefone, em português, inglês ou espanhol, o Takeo procura não fazer destaque disso. Ele pode deixar passar algum, e o
  áudio e as legendas continuam com o que foi dito: confira os três antes de publicar.
- **Quanto acerta**, sem IA. A última medida usou 12 narrações que uma IA escreveu para este teste; não são gravações de
  pessoas, e nelas todas as palavras chegaram certas ao Takeo. Foram 73 destaques:
  - **O lugar:** 95% estavam em pontos que a mesma IA tinha marcado como os que um editor escolheria, 5% não faziam
    diferença e nenhum estava em um lugar errado. Nas quatro medidas anteriores, 9 de 294 estavam.
  - **O texto:** para dois leitores, também de IA, cerca de 6 em cada 10 estavam prontos, 3 em cada 10 diziam pouco e 1 em
    cada 9 dizia algo errado. Os textos errados que eles acharam foram corrigidos depois da medida; em outros vídeos vão
    aparecer outros.
  - **As palavras trocadas:** em outro teste, o menor modelo de voz do Takeo ouviu 7 horas de pessoas lendo frases soltas
    em português, inglês e espanhol, do acervo público [FLEURS](https://huggingface.co/datasets/google/fleurs)
    (CC BY 4.0). Dessas gravações saíram 24 destaques, e 4 mostravam uma palavra ou um número que ninguém disse. Sem
    conferir a certeza de cada palavra, sairiam 67, e 32 teriam esse erro. Com 16 narrações lidas por vozes sintéticas,
    foram 4 de 31. Parte das regras foi ajustada com as gravações desses dois testes. Falta medir com uma pessoa
    explicando algo do começo ao fim.

  Leia cada destaque antes de publicar. As narrações das cinco medidas estão em
  `crates/takeo-core/src/autoedit/peaks/narrations.json`, e um teste falha se uma mudança baixar de 80% os acertos de
  lugar.

## Privacidade

- O que você digita nunca é gravado, só atalhos e teclas com nome (como Enter).
- Quando o som do computador fica de fora, o Takeo só mede o volume dele, neste computador, para avisar que algo está
  tocando. Nada desse som é gravado. Com os avisos desligados, nem o volume ele mede.
- A chave da IA fica no cofre de senhas do sistema, nunca em arquivo.
- Para pôr o rosto no centro da câmera, o Takeo procura no próprio computador onde ele está. Ninguém é reconhecido, e a
  posição do rosto não é enviada a lugar nenhum: fica só no projeto.
- Vídeo e imagem não são enviados à IA, só texto. O áudio só sai do computador se você escolher a transcrição na nuvem.
- *In English:* what you type is never recorded, only shortcuts and keys with a name (such as Enter). When the sound of
  the computer is left out, Takeo only measures how loud it is, on this computer, to warn you that something is playing;
  nothing of that sound is recorded, and with the reminders turned off it is not even measured. To keep your face in the
  centre of the camera, Takeo looks for it on this computer: nobody is recognised, and where it is stays in the project.
  The key of the AI is kept in the password vault of the system, never in a file. Video and pictures are not sent to the
  AI, only text; audio leaves the computer only if you choose to transcribe in the cloud.

## Atualizações

O Takeo procura uma versão nova logo depois de abrir e a cada quatro horas, baixa enquanto você trabalha e faz a troca
quando você clica em "Reiniciar para atualizar" ou fecha o programa. Nunca durante uma gravação ou uma exportação, nem
com algo por salvar. Se a versão nova não abrir, a anterior volta.

O número da versão está sempre na tela inicial. Em Configurações, "Sobre o Takeo" mostra a data dela, o andamento da
atualização e o que mudou, e tem o botão para desligar a atualização automática.

- As versões sem número na tela inicial não se atualizam: baixe o instalador mais uma vez.
- No Mac, arraste o Takeo para Aplicativos. De dentro do instalador (.dmg) ele não consegue se trocar.

### Permissões no Mac

O macOS liga as permissões de gravar a tela, a câmera e o microfone à assinatura do app. O Takeo ainda não tem uma
assinatura da Apple (Developer ID), e a que ele tinha mudava a cada versão: cada atualização perderia as permissões.
Agora a assinatura traz um requisito fixo, só o nome `app.ubiqx.takeo`, e as permissões devem passar de uma versão para
a outra. É o que a [nota técnica TN3127](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)
da Apple descreve e o que se viu nos Macs do GitHub (macOS 15.8 e 26.7): um programa de teste assinado assim manteve as
três permissões na versão seguinte. Com o próprio Takeo, ainda falta confirmar.

- **O preço:** outro programa assinado do mesmo jeito, com esse mesmo nome, herda as permissões. Um programa malicioso
  que já rode nesse Mac poderia gravar a tela sem uma nova pergunta. Só uma Developer ID resolve: com
  `TAKEO_SIGN_IDENTITY`, o `packaging/macos/bundle.sh` já assina com ela, e o macOS pergunta mais uma vez.
- **A permissão aparece ligada e o Takeo não grava?** Ela ficou presa a uma versão antiga. Feche o Takeo, rode
  `tccutil reset All app.ubiqx.takeo` no Terminal e abra de novo. A primeira versão que se atualiza sozinha já faz isso,
  uma vez.
- **A chave da IA também muda de dono.** Nas Chaves do Mac, o que uma versão salvou só ela lê sem perguntar. Por isso, em
  cada atualização automática a versão antiga entrega a chave à nova, por um canal direto entre as duas, sem passar pelo
  disco. Quem salvou a chave numa versão instalada à mão vê o pedido da senha do Mac uma única vez.

## Desenvolvimento

```bash
cargo run -p takeo-app        # interface
cargo run -p takeo-cli -- doctor
cargo test --workspace
node --test packaging/publish.test.mjs
packaging/macos/bundle.sh     # Takeo.app, DMG e arquivo de atualização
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
| `takeo-fetch` | Downloads conferidos, que continuam de onde pararam |
| `takeo-update` | Procura, confere e instala versões novas |
| `takeo-app`, `takeo-cli` | Interface e linha de comando |

O reconhecimento de voz compila o whisper.cpp: precisa de CMake, de um compilador de C++ e da libclang (no Windows,
instale o LLVM), e o `cargo` tem de rodar dentro desta pasta, onde está a configuração em `.cargo/config.toml`.

No Linux o Takeo compila e roda para desenvolvimento, com o `ffmpeg` no lugar dos codificadores do sistema.

### Versões

Cada push nesta pasta, na `main` ou na branch padrão, vira a versão `0.1.<número da execução>`, se os testes dos três
sistemas passarem. O `packaging/publish.mjs` assina os arquivos com a chave minisign dos outros produtos deste repositório
(`TAURI_SIGNING_PRIVATE_KEY`), confere com `packaging/updates.pub`, a chave que vai dentro do programa, e publica na
release `takeo-continuous`. A lista que o programa lê, `takeo-latest.json`, muda por último. Sem a chave, nada sai.

- Antes de cada entrega, escreva uma seção no alto do [CHANGELOG.md](CHANGELOG.md), em português e em inglês: é o que
  aparece em "O que mudou".
- O número da versão faz parte do que é assinado: um arquivo antigo não passa por novo, e ninguém volta de versão.
- Compilado à mão, sem número, o Takeo nunca procura atualizações.
- No CI, `packaging/macos/smoke.sh` e `packaging/windows/bundle.ps1` instalam o pacote pronto e fazem uma atualização de
  verdade com ele.

## Licença

MIT. As obras de terceiros estão em [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
