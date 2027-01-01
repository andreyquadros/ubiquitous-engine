//! The words that the lock knows, of all the languages together: people say "o password" and "el login".

use super::known::is;

/// Opens something, whatever it is made of.
pub(super) const PASSWORD: &str =
    "senha|senhas|password|passwords|passcode|passcodes|passphrase|passphrases|contraseña|contraseñas|pin|\
     pins|pines|nip|nips|cvv|cvc|credencial|credenciais|credential|credentials|credenciales|seña";
/// These have one, or are one when it is said what they are: "o wifi é girassol", "the gate is 4482".
pub(super) const LOCKS: &str =
    "wifi|wifis|login|logins|username|cofre|cadeado|cadeados|candado|padlock|lockbox|fechadura|cerradura|\
     cerrojo|interfone|keypad|catraca|portão|portón|alarme|alarma|alarm|roteador|router|módem|modem|caixinha|\
     cajita|locker|combinação|combinación|combination|palabraclave|palavrachave|alias|casillero|taquilla";
/// So are these, but people also speak of them for other reasons: "o código tem 300 linhas".
pub(super) const CODES: &str =
    "código|códigos|codigo|code|codes|token|tokens|usuário|usuários|usuario|usuarios|user|users|acesso|\
     acessos|acceso|accesos|licença|licencia|license|extension|extensión|ramal|teclado|gate|garage|garagem|\
     garaje|reja|safe|fuerte|serial|webhook|lock|combo";
/// "Dile a Juan que la clave es el gato negro"
pub(super) const TELL: &str = "dile|dígale|díganle|avísale|avisa|pásale|tell";
/// Who comes in. What comes right after it is a name: "usuário maria silva".
pub(super) const WHO: &str = "usuário|usuario|user|username|login";
/// These open something when it is said what: "la clave del portón", "the key of the safe".
pub(super) const KEYS: &str = "clave|claves|chave|chaves|key|keys|segredo|secreto|secret|macete|truco";
pub(super) const DOORS: &str =
    "wifi|cuenta|conta|account|correo|email|gmail|red|rede|network|usuario|usuário|user|acceso|acesso|access|\
     tarjeta|cartão|card|instagram|facebook|whatsapp|tiktok|sistema|system|app|aplicativo|programa|producto|\
     produto|product|licencia|licença|license|aula|portal|plataforma|platform|entrar|abrir|acceder|acessar|\
     log|login|segurança|seguridad|security|client|puerta|porta|door|servidor|server|oficina|edificio|prédio|\
     building|computador|computadora|computer|pc|notebook|celular|iphone|tablet|ipad|elevador|mala|evento|\
     event|grupo|group|activación|ativação|activation|habitación|cuarto|quarto|room|caja|bodega|gimnasio|gym|\
     academia|impresora|impressora|printer|tele|tv|disney|spotify|hbo|youtube|icloud|google|portátil|\
     administrador|admin|equipos|examen|prova|exam|streaming|depto|apto|recepción|recepção|archivo|arquivo|\
     documento|pdf|zip|planilla|planilha|carpeta|pasta|pendrive|usb|drive|dropbox";
/// "La clave de la puerta es el perro azul": somewhere that opens. But "la clave de Instagram es el
/// contenido".
pub(super) const PLACES: &str =
    "aula|puerta|porta|door|oficina|edificio|prédio|building|habitación|cuarto|quarto|room|caja|bodega|\
     impresora|impressora|printer|computadora|computador|computer|pc|notebook|celular|correo|email|gmail|\
     cuenta|conta|tarjeta|cartão|servidor|server|zip|archivo|arquivo|pdf|depto|apto|elevador|mala|tablet|\
     ipad|portátil";
/// And of these nobody says what they depend on: "la clave del portón es el gato negro".
pub(super) const DEVICES: &str =
    "wifi|router|roteador|módem|modem|cofre|safe|fuerte|alarme|alarma|alarm|portão|portón|gate|reja|garaje|\
     garage|garagem|cadeado|candado|padlock|maleta|suitcase|locker|lockbox|laptop|ordenador|netflix|zoom|\
     cajero|caixinha|cajita|fechadura|cerradura|webhook|api";
/// Digits after one of these are somebody's, however few they are.
pub(super) const DOCUMENTS: &str =
    "cpf|cnpj|rg|cnh|ssn|dni|nie|nif|nit|rfc|curp|cuit|cuil|rut|ine|passaporte|passport|pasaporte|cédula|\
     cedula|carnet|carné|carteirinha|póliza|apólice|protocolo|placa|iban|pix|cvv|cvc|série|serie|serial";
/// And these are, when it is said that it is that number, or how it ends.
pub(super) const NAMES: &str =
    "documento|document|license|licence|licencia|habilitação|matrícula|matricula|cartão|card|tarjeta|\
     poupança|agência|agencia|chave|key|otp|id|identidade|identidad|identity|carteira|telefone|phone|\
     teléfono|celular|móvil|whatsapp|zap|cep|zip|final|visa|mastercard|dígitos|digits|inscrição|social|sms|\
     ddd";
pub(super) const IS: &str =
    "é|is|es|foi|era|was|fue|será|são|son|are|eram|eran|isnt|wasnt|arent|its|thats|seja|sea|sería|seria|been|\
     sendo|siendo|being|fosse|fuera|were";
/// And what comes after these is what it is now: "a senha continua girassol", "ends with 55".
pub(super) const BECOMES: &str =
    "ficou|fica|ficar|virou|vira|continua|segue|quedó|queda|quedar|sigue|sigo|became|becomes|remains|stays|\
     dice|diz|says|spells";
/// "Mudou pra girassol", "cambié la clave del wifi a girasol"
pub(super) const TURNED: &str =
    "mudou|mudei|mudamos|mudaram|muda|troquei|trocou|trocamos|trocaram|cambié|cambió|cambiamos|cambiaron|\
     cambia|changed|change|changes|set|pasó|passou|reset|starts|ends|start|end|termina|começa|empieza|\
     terminam|acaba";
pub(super) const INTO: &str = "a|para|pra|to|with|com|con|em|en|in|por|pro|al|ao|as|como";
/// Said between "is" and what it is.
pub(super) const STILL: &str =
    "não|no|not|nunca|never|agora|ahora|now|ainda|todavía|aún|still|sempre|siempre|always|just|só|solo|sólo|\
     only|mais|más|really|mesmo|também|también|also|actually|basically|tipo|like|simplesmente|literalmente|\
     assim|así|aqui|aquí|here|aí|ahí|lá|there|siendo|sendo|que|that|be|ser|entonces|então|so|then|já|ya";
pub(super) const NOT: &str =
    "não|nunca|jamais|nem|evite|evita|not|never|dont|avoid|no|jamás|ni|cannot|cant|shouldnt|mustnt|isnt|\
     arent|wasnt|stop|pare|deja|sem|without|sin";
/// "Não esquece de" is no denial.
pub(super) const FORGET: &str = "esqueça|esquece|esqueçam|esquecer|olvides|olviden|olvide|olvidar|forget";
pub(super) const MAY: &str =
    "pode|podem|deve|devem|should|must|can|be|puede|pueden|debe|deben|debería|deveria";
pub(super) const BUT: &str =
    "mas|but|pero|porque|because|pois|então|so|entonces|ou|or|enquanto|while|mientras|se|if|si";
pub(super) const AND: &str = "e|and|y";
pub(super) const ARTICLES: &str = "o|os|as|um|uma|uns|umas|the|an|el|la|los|las|un|una|unos|unas|a|lo";
pub(super) const WHOSE: &str =
    "meu|minha|meus|minhas|seu|sua|seus|suas|nosso|nossa|nossos|nossas|my|your|his|her|our|their|its|mi|mis|\
     tu|tus|su|sus|nuestro|nuestra|nuestros|nuestras|esse|essa|esses|essas|este|esta|estes|estas|this|these|\
     those|that|ese|esa|esos|esas|estos|dele|dela";
/// Whoever says these speaks to everybody: "your password needs symbols".
pub(super) const YOURS: &str = "your|tu|tus|sua|seu|suas|seus|su|sus|their";
/// Any password, and not one of somebody: "uma senha", "every password".
pub(super) const ANY: &str =
    "uma|um|an|una|un|cada|each|every|any|qualquer|cualquier|nenhuma|nenhum|ninguna|ningún|no|sem|without|\
     sin|outra|another|otra|one|toda|todo|all|many|muitas|muchas|most|more|mais|más|less|menos|que|than|de|\
     of|tipo|sola|só";
pub(super) const THESE: &str =
    "as|os|las|los|the|minhas|meus|my|mis|nossas|our|nuestras|essas|esas|these|estas|duas|dois|dos|two|três|\
     tres|three|quatro|four|cuatro|both|ambas";
/// Before a number, a phone, or what somebody asks for: "digita aí 482190".
pub(super) const TYPES: &str =
    "digita|digite|digitem|digitar|digitei|digito|digitou|digitam|digitamos|digitando|type|types|typed|\
     typing|enter|enters|entered|dial|disca|disque|discar|aperta|aperte|apertar|press|punch|hit|marca|marque|\
     marquen|marcas|marcan|marcar|teclea|teclee|tecleen|teclean|tecleas|teclas|tecleo|teclear|escribe|\
     escriba|escriban|escriben|escribes|escribo|escribí|escribimos|escribir|escribiendo|ingresa|ingrese|\
     ingresas|ingresen|ingresan|presiona|presionas|oprime|pulsa|pulsas|insere|insira|inserir|inserta|\
     insertas";
/// What somebody does to a password: "coloca girassol na senha".
pub(super) const PUTS: &str =
    "usa|use|uso|usei|usava|usavam|usar|usou|usam|usan|using|used|uses|usé|usaba|usaban|usas|usen|usem|\
     usamos|usando|coloca|coloco|coloque|coloquem|coloquei|colocou|colocar|colocamos|põe|ponho|ponha|ponham|\
     pôr|bota|bote|botem|boto|botei|botou|botar|botamos|put|puts|pon|pones|pone|ponen|ponga|pongan|pongo|\
     puse|puso|pusimos|poner|ponemos|poned|poné|ponle|ponles|ponele|ponlo|póngale|pónganle|metes|agrego|\
     agregas|escreve|escreva|escrevo|escrever|write|cola|colei|copia|copy|paste|pega|dice|diz|says|choose|\
     chose|escolhi|escolhe|elegí|defini|definimos|criei|criamos|creé|tentei|tenta|tried|try|intenté|probé|\
     prueba|testei|dije|falei|disse|said|respondo|respondi|respondes|answered";
pub(super) const ENTERS: &str =
    "entra|entre|entro|entrem|entram|entrar|entrei|loga|logo|logar|loguei|logam|log|logs|logged|logging|sign|\
     signs|signed|acessa|acesse|acesso|acessar|entras|entran|ingresa|ingresas|ingresar|iniciamos|inicia|\
     iniciar|inicias|conecta|conectan|conectas|conecte|conecten|conectar|ativa|activa|entrou|entramos|\
     entráis|entrás|entres|entré|acceder|accedes|desbloqueia|unlock|unlocks|desbloquea";
pub(super) const WITH: &str = "com|with|con|using|usando";
/// "E clica em entrar": what came before goes there.
pub(super) const CLICKS: &str = "clica|clique|clico|clicar|click|haz|aperta|press|hit|dale|dá|toca";
pub(super) const LOGIN: &str = "entrar|login|acessar|acceder|ingresar|conectar|connect|logar";
/// Seven digits after one of these are a phone.
pub(super) const CALLS: &str =
    "call|text|ring|liga|ligue|liguem|ligar|chama|chame|chamar|llama|llame|llamen|llámame|llámanos|llamar|\
     márcame";
/// A code that everybody may have: "usa o código BLACK50 no carrinho e você leva 50% de desconto".
pub(super) const OFFERED: &str =
    "cupom|cupón|coupon|promo|promoção|promoción|desconto|descontos|descuento|descuentos|discount";
/// The same when they are said together with the code.
pub(super) const OFFERS: &str = "off|carrinho|carrito|cart|checkout|compra|compras|purchase|frete|shipping";
/// After one of these a number says how much, whatever comes next.
pub(super) const COSTS: &str =
    "custa|custou|custava|custam|vale|valia|valem|paguei|pagou|pago|pagar|cobra|cobrou|cobrei|preço|valor|\
     total|soma|dá|deu|igual|resultado|faturei|faturou|vendi|costs|cost|paid|pay|price|worth|sum|equals|\
     cuesta|costó|cuestan|pagué|precio|suma|por|for|apenas|around|about|uns|umas|unos|unas|quase|casi|almost";
/// And after these it says which one: "lei 14133", "erro 1064".
pub(super) const NUMBERED: &str =
    "página|páginas|page|pages|linha|linhas|line|lines|línea|líneas|artigo|artigos|artículo|article|lei|ley|\
     law|versão|version|versión|modelo|model|capítulo|capítulos|chapter|chapters|aula|aulas|lição|lessons|\
     erro|error|port|puerto|item|itens|exercício|exercícios|iso|nbr|rtx|gtx|windows|office|android|iphone|\
     ios|python|excel|célula|cell|ano|anos|year|years|año|años|dia|dias|day|days|día|días|casa|casas|em|in|\
     en|desde|since|until|até|hasta|from|entre|between|top|copa|brasil|número|number|nota|sala|loja|passo|\
     step|paso|semana|week|nível";
/// And before a digit that is glued to them they are the name of something: "html5".
pub(super) const TECH: &str =
    "html|css|php|java|vue|sha|base|utf|ipv|wpa|usb|hdmi|ddr|win|node|swift|next|web";
/// So are these, where nothing is said of a password: "a API usa OAuth2", but not "coloca a senha, unity5".
pub(super) const PROGRAMS: &str =
    "oauth|aes|fido|hs|rsa|tls|http|wifi|auth|bootstrap|angular|laravel|django|ubuntu|debian|photoshop|\
     premiere|blender|unity|unreal";
pub(super) const BOTH: &str =
    "2fa|1password|7zip|2d|3d|b2b|b2c|p2p|e2e|w3c|k8s|i18n|s3|ec2|ps2|ps3|ps4|ps5|mp3|mp4|mp5|v1|v2|v3|v4|\
     a3|a4|a5|i3|i5|i7|i9|m1|m2|m3|m4|f1|f2|f3|f4|f5|f6|f7|f8|f9|f10|f11|f12|h264|h265|x86|x64|md5|es5|es6|\
     co2|h2o|y2k|c4d";
/// Units that are only written right after a number.
pub(super) const GLUED: &str = "min|kg|cm|mm|ml|fps|hz|mhz|ghz|tb|mp|k|m|mi|bi|p|x|h|s|d|g|º|ª|st|nd|rd|th";
/// So are these, where nothing is said of a password.
pub(super) const MEASURES: &str =
    "khz|kbps|mbps|gbps|dpi|ppi|mah|kwh|kw|hs|hrs|am|pm|seg|oz|lb|lbs|ft|mg|kcal|cal|db|pts|rem";
/// Where "B3" is only where something is.
pub(super) const SHEET: &str =
    "célula|células|cell|cells|celda|celdas|planilha|planilhas|planilla|planillas|spreadsheet|spreadsheets|\
     hoja|hojas|sheet|sheets|excel|coluna|colunas|columna|columnas|column|columns|linha|linhas|fila|filas|\
     row|rows|fórmula|fórmulas|formula|formulas";
/// Before a year.
pub(super) const DATES: &str =
    "em|in|en|de|of|del|desde|since|until|até|hasta|from|by|ano|year|año|entre|between";
/// "Termina em 4821", "ends in 4821"
pub(super) const ENDS: &str =
    "termina|terminam|terminada|terminado|terminan|terminava|terminaba|ends|ending|ended|final|acaba|começa|\
     starts|empieza";
pub(super) const OPENED: &str =
    "abre|abrem|abren|abro|abrir|abrimos|open|opens|opened|destrava|destravar|desbloqueia|desbloquea|unlock|\
     unlocks|entra|entro|entras|entramos|enter|desliga|desarma|desactiva|desativa|apaga";
/// "Two fives", "dos cincos"
pub(super) const MANY: &str =
    "ones|twos|threes|fours|fives|sixes|sevens|eights|nines|cincos|setes|sietes|noves|nueves|oitos";
/// "Primeiro número 32", "the last digit is 5"
pub(super) const ORDER: &str =
    "primeiro|segundo|terceiro|quarto|último|primer|primero|tercer|tercero|cuarto|first|second|third|fourth|\
     last";
pub(super) const MONTHS: &str =
    "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro|enero|febrero|\
     marzo|mayo|junio|julio|septiembre|octubre|noviembre|diciembre|january|february|march|april|may|june|\
     july|august|september|october|november|december";
/// A number as large as the one of a document, said in one go.
pub(super) const BIG: &str = "mil|milhão|milhões|thousand|million|millón|millones";
/// What numbers its things besides: "fase 2", "quarto 312".
pub(super) const MODELS: &str =
    "fase|etapa|módulo|module|opção|opción|option|grupo|group|turma|bloco|block|parte|part|exemplo|example|\
     ejemplo|regra|rule|regla|dica|tip|consejo|cena|scene|escena|método|method|plano|plan|phase|stage|level|\
     nivel|sub|canal|channel|rua|street|calle|avenida|avenue|apartamento|apartment|apto|quarto|room|andar|\
     floor|piso|mesa|table|tamanho|size|talla|kit|camisa|ônibus|bus|autobús|voo|flight|vuelo|km|rota|route|\
     ruta|highway|br|classe|class|clase|temporada|season|episódio|episode|episodio|questão|question|pergunta|\
     pregunta|figura|figure|tabela|gráfico|slide|slides|cláusula|inciso|anexo|galaxy|core|ryzen|gpt|web|xbox|\
     playstation|boeing|airbus|vitamina|omega|ômega|covid|formula|fórmula|assento|seat|fila|row|pista|gate|\
     portão|bloque|unidade|unidad|unit";
/// How the digits of a number are said one by one, besides the numbers from two on.
pub(super) const DIGITS: [(&str, &str); 3] = [
    ("zero|cero|oh", "0"),
    ("um|uma|uno|un|una|one", "1"),
    ("meia", "6"),
];
/// Numbers in one language and something else in another: they only count beside one.
pub(super) const ALONE: &str = "um|uma|uno|un|una|one|once|dos|das|meia|oh|sex|ten";
/// Between two numbers of the same row: "7 3 9 e 1", "48 traço 21".
pub(super) const JOINS: &str =
    "e|and|y|traço|hífen|dash|guion|guión|ponto|punto|dot|barra|slash|dígito|digit|depois|then|o|el|the|\
     larga|corta";
/// "1200 pra 4000 clientes", "de 40 em 40 minutos"
pub(super) const TO: &str =
    "pra|para|to|a|até|hasta|ou|or|o|u|contra|versus|vs|e|and|y|em|en|in|by|por|x|de|dos|das|of";
/// "40 por dia", "3 a day", "500 ao mês"
pub(super) const RATE: &str = "por|per|a|al|ao|à|an|each|every|cada|na|la";
/// "Easy to remember", "fuerte para ellos"
pub(super) const ALL_OF: &str = "to|of|for|para|pra|de|a|que";
/// How somebody says how it is written.
pub(super) const SPELT: &str =
    "tudo|todo|all em|en|in? minúsculo|minúscula|minúsculas|maiúsculo|maiúscula|maiúsculas|mayúscula|\
     mayúsculas|lowercase|caps|uppercase|junto|together / todas|toda|todo juntas|junta|junto / em|en|in|with|\
     con|com minúsculo|minúscula|minúsculas|mayúscula|mayúsculas|lowercase|caps / sem|sin|no|without espaço|\
     espaços|espacio|espacios|space|spaces / sem|sin|no|without acento|acentos|accent|accents / all? one \
     word / junto";
pub(super) const LETTER: &str = "a|b|c|d|e|f|g|h|i|j|k|l|m|n|o|p|q|r|s|t|u|v|w|x|y|z";
pub(super) const CAPITAL: &str = "maiúsculo|maiúscula|minúsculo|minúscula|mayúscula";
pub(super) const SPELLS: &str = "soletro|soletra|soletrar|soletrando|deletreo|deletrea|deletrear|deletreando";
/// The names of the letters that are nothing else.
pub(super) const LETTERS: &str =
    "jota|hache|agá|cedilha|cedilla|equis|xis|zeta|zê|erre|efe|eme|ene|uve|ípsilon|bê|pê|ce";
/// And of the ones that are other words too: "con la ele mayúscula".
pub(super) const LETTERS_TOO: &str =
    "ele|éle|ese|esse|ésse|te|tê|be|cê|dê|pe|quê|ge|gê|ka|cá|eles|esses|erres";
/// "Bravo Alpha seven seven Delta"
pub(super) const RADIO: &str =
    "alpha|alfa|bravo|charlie|delta|echo|foxtrot|golf|hotel|india|juliet|juliett|kilo|lima|mike|november|\
     oscar|papa|quebec|romeo|sierra|tango|uniform|victor|whiskey|xray|yankee|zulu";
pub(super) const DOUBLES: &str = "doble|double|duplo|triple|triplo";
/// Said of a letter that gives its place to a digit, or the other way around.
pub(super) const SWAPS: &str =
    "cambiar|cambio|cambia|cambias|trocar|troca|troco|trocando|change|changing|replace|replacing|swap|\
     swapping|turn|turning|reemplazar|sustituir|substituir|instead|lugar|vez";
pub(super) const DRAWS: &str =
    "desenha|desenho|desenhar|desenhe|dibuja|dibujas|dibujo|dibujar|draw|draws|trace|patrón|padrão|pattern|\
     desbloquea|desbloqueia|unlocks|unlock";
pub(super) const SYMBOLS: &str =
    "arroba|exclamação|exclamación|exclamation|asterisco|asterisk|hashtag|sustenido|underline|underscore|\
     cerquilha";
/// Only beside what opens something.
pub(super) const SIGNS: &str =
    "numeral|estrela|estrella|star|pound|jogo|ponto|punto|dot|traço|hífen|dash|guion|guión";
pub(super) const TURNS: &str = "direita|esquerda|right|left|derecha|izquierda";
/// Said between the numbers of a combination: "gira até o 32, volta até o 17".
pub(super) const DIALS: &str =
    "gira|giras|gire|girar|turn|spin|rotate|volta|volte|vuelve|vuelves|back|go|vai|vá|ve|aperta|press|marca|\
     luego|after|finally|fim|final|fin|finalmente|último|then|depois";
/// Who is told to keep it is told what it is.
pub(super) const KEEP: &str =
    "anota|anote|anotem|anoten|guarda|guarde|guardem|lembra|lembre|lembrem|decora|decore|esquece|esqueça|\
     esqueçam|esquecer|grava|gravem|apunta|apunte|apunten|recuerda|recuerde|recuerden|olvides|olvide|olviden|\
     write|note|remember|forget|memorize|copia|copy";
/// Said between a secret and what it is, or before an answer: "girassol. Olha, essa é a senha".
pub(super) const ASIDE: &str =
    "olha|olhe|né|então|pronto|gente|pessoal|tá|ok|okay|bom|bem|certo|viu|look|so|well|right|guys|mira|miren|\
     bueno|entonces|pues|listo|vale|chicos|ah|oh|hum|é|eh|yeah|yes|yep|sim|sí|calma|peraí|espera|wait|\
     seguinte|acho|achava|creo|think|guess|believe|i|eu|yo|ela|ele|it|esse|essa|that|this|isso|esa|ese|eso|\
     aqui|aquí|here|agora|ahora|now|aí|ahí|lá|there|depois|luego|then|e|y|and|que|você|cê|vocês|you|tú|le|se|\
     lo|la|também|también|also|tem|just|only|só|solo|tipo|like|segue|chama|llama|called|said|falei|disse|\
     dije|ya|já|por|fim|finalmente|finally|primeiro|primero|first|era|foi|was";
/// Another password than the one of the house: "para invitados es tortuga verde".
pub(super) const GUESTS: &str = "invitados|visitantes|convidados|guests";
/// Questions that only one person answers: "qual o nome da sua mãe?"
pub(super) const OWN: &str =
    "mãe|mother|madre|mothers|mamá|pai|father|padre|cachorro|cachorra|dog|perro|perra|pet|mascota|gato|cat|\
     escola|school|escuela|carro|car|coche|rua|street|calle|professor|professora|teacher|profesor|nascimento|\
     birth|nacimiento|nasceu|nasci|nací|born|naciste|solteira|solteiro|maiden|soltera|avó|avô|grandmother|\
     abuela|casamento|wedding|boda|filha|filho|hija|hijo|daughter|son|esposa|wife|marido|husband|dogs|pets|\
     moms|infância|infancia|childhood";
pub(super) const ASKED: &str =
    "pergunta|perguntou|perguntam|pregunta|preguntó|preguntan|asks|asked|asking|question|pide|pidió|piden|\
     pede|pediu|pedem|respuesta|resposta|answer";
pub(super) const CALLED: &str =
    "nome|name|nombre|data|date|fecha|onde|where|dónde|donde|qual|what|cuál|chama|chamava|llama|llamaba|\
     called|named|cidade|city|ciudad|ano|year|año|aniversário|cumpleaños|birthday|primeiro|primeira|primer|\
     primera|first";
/// What is somebody's own, and what many choose: "la clave es el cumpleaños de mi mamá".
pub(super) const PERSONAL: &str =
    "nome|name|nombre|sobrenome|surname|apellido|apellidos|aniversário|cumpleaños|birthday|nascimento|\
     nacimiento|birth|boda|casamento|wedding|aniversario|anniversary";
/// "Um QR code que não abria nada", "o código de barras", "the source code"
pub(super) const OTHER: &str =
    "qr|barras|bar|fonte|source|fuente|abierto|aberto|open|limpo|clean|limpio|aberta|postal|erro|erros|error|\
     errors|errores|status|http|cor|cores|color|colores|colors|colour|hex";
/// After these it is another thing: "the password manager", "a password reset".
pub(super) const COMPOUND: &str =
    "manager|managers|reset|resets|field|fields|box|page|screen|policy|policies|rule|rules|theft|leak|leaks|\
     breach|breaches|attack|attacks|problem|problems|generator|strength|length|security|protection|sharing|\
     reuse|recovery|link|request|requests|fatigue|habits|list|change|changes|review|editor|base|system|\
     number|numbers|name|names|time|times|form|error|errors";
/// In Spanish it is also what everything depends on: "la clave es la constancia", "la clave es practicar".
pub(super) const CLAVE: &str = "clave|claves";
const VIRTUES: &str =
    "trabajo|orden|tiempo|ahorro|respeto|equilibrio|ritmo|foco|enfoque|esfuerzo|cariño|humildad|contenido|\
     equipo|disciplina|rutina|servicio|diseño|planear|agua|calma|amor|contexto|método|práctica|mucha|mucho|\
     buen|buena|menos|más|pocas|pocos|todo|cada|nunca|siempre|limpieza|escuta|treino|estudo|planejar|\
     disciplina|coragem|calma|paixão|força|fuerza|fe|fé|vontade|garra|energia|energía|trabalho|respeito|\
     descanso|sono|sueño|focus|love|trust|work|patience|discipline|courage|effort|practice|simplicity|\
     passion|energy|sleep|marketing|vendas|ventas|sales|gratidão|ganas|confianza|confiança|família|familia|\
     family|deus|dios|god|jesus|jesús|time|teamwork|speed";
const ABSTRACT: [&str; 25] = [
    "ncia", "idad", "ltad", "ción", "sión", "ção", "são", "tud", "tude", "anza", "ança", "ismo", "eza", "ez",
    "idade", "mento", "miento", "ment", "ness", "ity", "ncy", "nce", "tion", "sion", "ship",
];
/// "Uma palavra: disciplina", "la clave es la constancia": what is praised, and nobody types.
pub(super) fn is_abstract(key: &str) -> bool {
    is(key, VIRTUES) || ABSTRACT.iter().any(|e| key.ends_with(e))
}
/// "Planejar", "hacerlo", "showing up". But not "tiger" nor "winter".
pub(super) fn is_an_act(key: &str, english: bool) -> bool {
    let ends = |x: &str, list: &[&str]| x.chars().count() > 4 && list.iter().any(|e| x.ends_with(e));
    let does = |x: &str| {
        ends(x, &["ar", "er", "ir", "ndo"]) && !x.contains(['á', 'é', 'í', 'ó', 'ú', 'â', 'ê', 'ô'])
    };
    let with = ["le", "les", "lo", "la", "los", "las", "se", "te", "nos"];
    ends(key, &["ing"])
        || !english && (does(key) || with.iter().any(|c| key.strip_suffix(c).is_some_and(does)))
}
