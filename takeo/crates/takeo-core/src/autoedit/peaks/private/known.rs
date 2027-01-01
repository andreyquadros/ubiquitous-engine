//! What is said *of* a password, in the languages that the finder knows, all together: people say "o
//! password" and "el login". Whatever is said beside one and is not here is taken for the password itself.

use crate::autoedit::peaks::lexicon::{self, Lang};

pub fn is(word: &str, list: &str) -> bool {
    list.split('|').any(|w| w == word)
}
pub fn languages() -> impl Iterator<Item = &'static Lang> {
    ["pt", "en", "es"].into_iter().filter_map(lexicon::of)
}
/// An article, a preposition, a pronoun or the like.
pub fn is_small(word: &str) -> bool {
    is(word, SMALL) || languages().any(|l| l.is_weak(word))
}
const SMALL: &str =
    "contra|against|versus|vs|sobre|entre|até|hasta|desde|durante|conforme|sob|perante|mediante|among|\
     between|beyond|despite|toward|towards|until|within|anymore|outro|outra|outros|outras|otro|otra|otros|\
     otras|other|others|another|disso|nisso|disto|nisto|desse|dessa|desses|dessas|deste|desta|destes|destas|\
     nesse|nessa|neste|nesta|sola|solas|sozinha|sozinho|pelo|pela|pelos|pelas|neles|nelas|nele|nela|dele|\
     dela|deles|delas|daí|dali|daqui|vez|ti|mim|si|sí|só|solo|sólo|only|comigo|contigo|consigo|conmigo|cual|\
     cuál|cuales|cuáles|quais|cuyo|onto|upon|off|yourself|myself|itself|themselves|mais|más|maior|menor|\
     melhor|pior|mayor|mejor|peor|biggest|best|worst|better|worse|bigger|menos|tanto|tanta|tantos|tantas|\
     mucho|mucha|muchos|muchas|muitos|muitas|poco|poca|pocos|pocas|pouco|pouca|poucos|poucas|many|much|few|\
     little|lot|lots|vários|várias|varios|varias|ambos|both|either|neither|nenhum|nenhuma|ningún|ninguna|\
     ninguno|alguém|alguien|ninguém|nadie|nada|nothing|nobody|anyone|anybody|someone|somebody|everyone|\
     everybody|everything|anything|something|algo|cualquier|cualquiera|qualquer|quaisquer|mismo|misma|mismos|\
     mismas|mesmo|mesma|mesmos|mesmas|same|próprio|própria|propio|propia|own|cuando|donde|aunque|embora|\
     although|though|since|once|twice|sempre|siempre|always|often|usually|nunca|never|jamais|jamás|hoje|hoy|\
     today|ontem|ayer|yesterday|amanhã|mañana|tomorrow|agora|ahora|now|logo|soon|tarde|cedo|temprano|early|\
     late|dentro|fora|fuera|inside|outside|perto|cerca|near|longe|lejos|far|anywhere|everywhere|nowhere|\
     somewhere|here|there|aqui|aí|aquí|ahí|together|junto|junta|juntos|juntas|apart|instead|além|además|\
     besides|inclusive|incluso|talvez|quizás|maybe|perhaps|claro|obrigado|gracias|thanks|please|favor|isso|\
     aquilo|porém|contudo|entretanto|however|whenever|wherever|whatever|cuanto|cuánto|cuánta|cuántas|cuántos|\
     quantos|quantas|quanta|quem|quien|who|what|where|when|onde|quando|como|cómo|qué|quién|dónde|cuándo|\
     primeiro|primeira|primero|primera|first|segundo|segunda|second|terceiro|terceira|tercero|tercera|third|\
     último|última|last|próximo|próxima|next|antes|depois|después|before|after|enfim|finalmente|finally|wont|\
     didnt|doesnt|wasnt|arent|couldnt|shouldnt|wouldnt|havent|hasnt|theyre|weve|hes|shes|whats|lets|youve|\
     heres";

/// What a password does, and what is done with one. In Portuguese and in Spanish the beginning of each verb,
/// and `ENDINGS` after it.
const VERBS: &str =
    "precis|necesit|dev|deb|pod|pued|expir|caduc|venc|proteg|prote|val|vaz|filtr|mud|cambi|troc|troqu|cri|\
     cre|coloc|coloqu|bot|us|digit|escrev|escrib|teclea|tecle|anot|guard|salv|esquec|esqueç|olvid|lembr|\
     recuerd|record|perd|perc|pierd|compartilh|compart|pass|pas|ped|peç|pid|entr|acess|acced|abr|fech|cierr|\
     cerr|confirm|repet|repit|resolv|resuelv|bloque|desbloque|recuper|redefin|restablec|ger|gener|cheg|chegu|\
     lleg|llegu|mand|envi|receb|recib|serv|sirv|funcion|descobr|descubr|roub|rob|hacke|invad|quebr|romp|clic|\
     cliqu|apert|aprieta|apriet|escolh|elig|eleg|selecion|seleccion|continu|termin|finaliz|pag|pagu|liber|\
     segur|fic|fiqu|qued|demor|lev|llev|tard|cust|cuest|cost|sofr|sufr|substitu|sustitu|acab|exist|adivinh|\
     adivin|descifr|decifr|cuid|deix|dej|tent|intent|prov|prob|prueb|test|atualiz|actualiz|ativ|activ|\
     desativ|desactiv|conect|desconect|baix|descarg|instal|cadastr|registr|evit|signific|ganh|gan|gost|gust|\
     sab|procur|busc|encontr|encuentr|mostr|muestr|olh|mir|esper|pergunt|pregunt|mistur|mezcl|combin|decor|\
     memoriz|aprend|acontec|suced|import|ajud|ayud|complic|facilit|configur|respond|avanç|volt|vuelv|volv|\
     segu|sigu|sig|cort|apag|limp|reinici|repass|revis|verific|valid|autentic|identific|permit|imped|garant|\
     melhor|mejor|pior|empez|empiez|começ|comec|comienz|comenz|inici|consegu|consig|logr|cont|cuent|obrig|\
     oblig|exig|recomend|recomiend|suger|sugier|reutiliz|copi|compar|control|gast|econom|ahorr|aument|dobr|\
     duplic|reduz|reduc|diminu|multiplic|demonstr|explic|ensin|enseñ|ating|toc|toqu|tom|lig|deslig|assin|baj|\
     sub|carreg|carg|defin|armazen|almacen|escond|ocult|apunt|criptograf|cifr|calcul";
const ENDINGS: &str =
    "o|a|as|am|an|amos|ou|ei|é|aram|aron|ar|arem|ando|ado|ada|ados|adas|ava|avam|aba|aban|aria|aría|ará|arán|\
     arão|ó|e|es|em|en|emos|eu|eram|ieron|er|erem|endo|iendo|ido|ida|idos|idas|ia|iam|ía|ían|iu|iram|ir|irem|\
     imos|i|í|ió|á|asse|esse|isse|ase|iese|arla|arlo|arlas|arlos|arle|arse|erla|erlo|erlas|erlos|erse|irla|\
     irlo|irlas|irlos|irse|ála|álo|êla|êlo|ila|ilo|ala|alo|ale|uir|ui|uiu|uye|uyó";
/// And the ones that have their own way.
const OTHERS: &str =
    "cobrado|cobrada|cobrados|cobradas|charged|billed|é|são|era|eram|foi|foram|ser|sendo|sido|está|estão|tá|\
     tão|estava|estavam|tava|estar|tem|têm|tinha|tinham|tiver|ter|teve|tendo|vai|vão|vou|vamos|ir|indo|faz|\
     fazem|fez|fazer|fazendo|faça|feito|feita|põe|pôr|põem|pus|pôs|ponho|ponha|dá|dão|deu|dar|dando|cai|caiu|\
     caem|cair|caíram|sai|saiu|sair|saem|sei|diz|dizem|dizer|disse|quer|querem|quero|queria|vê|ver|viu|vem|\
     veio|vir|vêm|lê|ler|pôde|some|somem|sumiu|sumir|sumiram|consiste|parece|parecem|tiene|tienen|tienes|\
     tengo|tenía|tener|tuvo|ten|va|van|vas|voy|hace|hacen|haces|hacer|hizo|haz|pon|pones|pone|ponen|poner|\
     pongo|ponga|puse|puso|da|dan|das|dale|dio|dando|cae|caen|cayó|caer|sale|salen|salir|dice|dicen|dije|\
     quiere|quieren|quieres|quiero|ve|ven|viene|vienen|venir|sepa|sepan|pudo|hay|habrá|están|estaba|estaban|\
     have|has|had|having|must|should|can|could|will|would|need|needs|needed|expire|expires|expired|protect|\
     protects|protected|leak|leaks|leaked|change|changes|changed|changing|set|reset|resets|create|creates|\
     created|creating|choose|chooses|chose|chosen|pick|use|uses|used|using|type|types|typed|typing|enter|\
     enters|entered|write|writes|wrote|written|writing|save|saves|saved|saving|forget|forgets|forgot|\
     forgotten|remember|remembers|remembered|lose|loses|lost|share|shares|shared|sharing|ask|asks|asked|\
     asking|open|opens|opened|unlock|unlocks|unlocked|lock|locks|locked|log|logs|logged|logging|sign|signs|\
     signed|signing|guess|guesses|guessed|guessing|crack|cracks|cracked|break|breaks|broke|broken|steal|\
     steals|stole|stolen|hack|hacked|confirm|confirms|confirmed|repeat|repeats|repeated|reuse|reuses|reused|\
     work|works|worked|click|clicks|press|presses|hit|hits|get|gets|got|getting|go|goes|went|going|take|\
     takes|took|taking|keep|keeps|kept|keeping|send|sends|sent|come|comes|came|make|makes|made|making|put|\
     puts|putting|give|gives|gave|given|stay|stays|fill|fills|start|starts|started|end|ends|stop|stops|cost|\
     costs|let|want|wants|see|sees|check|checks|wait|waits|know|knows|knew|find|finds|found|say|says|said|\
     show|shows|tell|tells|told|look|looks|looking|try|tries|tried|trying|help|helps|happen|happens|lasts|\
     matter|matters|mean|means|care|depends|call|calls|called|buy|pay|pays|paid|spend|run|runs|turn|turns|\
     move|moves|add|adds|added|remove|removes|require|requires|replace|replaces|prevent|prevents|avoid|\
     avoids|grew|grow|grows|doubled|dropped|cut|submit|continue|finish|scan|scans|copy|paste|download|\
     install|update|updates|updated|disappear|disappearing|reusing|encrypts|store|stores";

/// How it is.
const DESCRIBES: &str =
    "perigoso|perigosa|arriscado|arriscada|peligroso|peligrosa|arriesgado|arriesgada|dangerous|risky|unsafe|\
     fraca|fracas|fraco|forte|fortes|obrigatória|obrigatório|opcional|segura|seguro|seguras|insegura|\
     inseguras|única|único|únicas|secreta|secreto|pessoal|temporária|provisória|importante|importantes|\
     essencial|longa|longas|curta|curtas|igual|iguais|diferente|diferentes|nova|novo|novas|velha|velhas|\
     antiga|antigas|proibido|proibida|proibidos|proibidas|permitido|permitida|obrigatório|obrigatória|\
     prohibido|prohibida|obligatorio|obligatoria|forbidden|allowed|mandatory|simples|fácil|fáceis|difícil|\
     difíceis|rápido|rápida|lento|lenta|sensível|válida|inválida|correta|correto|errada|errado|certa|certo|\
     boa|bom|boas|ruim|ruins|padrão|atual|anterior|mestra|numérica|numéricas|alfabética|mista|complexa|\
     complexas|complicada|complicadas|repetida|repetidas|vulnerável|inútil|inteira|suficiente|criptografada|\
     aleatória|comum|comuns|coisa|coisas|tudo|falsa|verdadeira|perfeita|ideal|weak|strong|stronger|weaker|\
     required|optional|safe|safer|secure|unique|secret|personal|temporary|important|essential|long|longer|\
     short|shorter|different|new|old|simple|easy|easier|hard|harder|sensitive|insensitive|case|valid|invalid|\
     correct|incorrect|wrong|right|good|bad|too|random|complex|complicated|common|default|current|previous|\
     encrypted|enough|useless|vulnerable|dead|annoying|worth|instant|slow|fast|faster|real|fake|main|extra|\
     big|small|free|gone|public|private|great|perfect|ready|done|fine|okay|débil|débiles|fuerte|fuertes|\
     obligatoria|obligatorio|temporal|esencial|larga|largas|corta|cortas|nueva|nuevo|nuevas|vieja|sencilla|\
     sencillo|correcta|correcto|incorrecta|buena|buenas|bueno|mala|malas|robusta|compleja|inútil|cifrada|\
     aleatoria|común|distinta|distintas|distinto|hidden|generated|hashed|blocked|automatic|automático|\
     automática|instantâneo|instantânea|instantáneo|instantánea|grátis|gratuito|gratuita|gratis|visível|\
     visible|ótima|ótimo|péssima|péssimo|terrible";
/// "Automaticamente" and "securely", but not "semente" nor "dragonfly".
const HOW: &str =
    "somente|solamente|really|simply|exactly|probably|safely|securely|immediately|automatically|constantly|\
     regularly|carefully|correctly|easily|quickly|slowly|currently|recently|totally|completely|absolutely|\
     definitely|obviously|monthly|weekly|daily|yearly|normally|generally|especially|directly";

/// Where it is used, what it is made of, and what else is said with it.
const THINGS: &str =
    "conta|contas|cuenta|cuentas|account|accounts|banco|bancos|bank|banks|site|sites|website|websites|página|\
     páginas|page|pages|sistema|sistemas|system|systems|aplicativo|aplicativos|app|apps|aplicación|\
     aplicaciones|programa|program|tela|telas|pantalla|screen|campo|campos|field|fields|botão|botón|button|\
     navegador|navegadores|browser|computador|computadora|ordenador|computer|celular|celulares|móvil|\
     telefone|teléfono|phone|phones|aparelho|aparelhos|dispositivo|dispositivos|device|devices|aparato|\
     internet|rede|red|network|web|wifi|email|emails|correo|correos|mensagem|mensaje|message|sms|link|enlace|\
     papel|paper|caderno|cuaderno|notebook|nota|note|lugar|lugares|place|places|lado|lados|sitio|sitios|casa|\
     porta|puerta|door|entrada|empresa|empresas|company|trabalho|trabajo|cliente|clientes|customer|customers|\
     usuário|usuários|usuario|usuarios|user|users|username|pessoa|pessoas|persona|personas|people|person|\
     gente|hacker|hackers|ladrão|ladrones|ladrón|thief|thieves|golpe|golpes|golpista|golpistas|estafa|scam|\
     scams|fraude|fraud|invasão|invasões|ataque|ataques|attack|attacks|breach|breaches|vazamento|vazamentos|\
     filtración|robo|robos|theft|segurança|seguridad|security|proteção|protección|protection|problema|\
     problemas|problem|problems|erro|erros|error|errores|errors|mistake|mistakes|regra|regras|regla|reglas|\
     rule|rules|dica|dicas|tip|tips|consejo|consejos|segredo|segredos|secrets|secretos|passo|passos|paso|\
     pasos|step|steps|cosa|cosas|thing|things|forma|formas|jeito|jeitos|manera|maneras|way|ways|tipo|tipos|\
     kind|kinds|exemplo|ejemplo|example|vezes|veces|times|time|tempo|tiempo|parte|partes|part|parts|elo|\
     eslabón|link|fator|fatores|factor|factores|factors|etapa|etapas|verificação|verificación|verification|\
     autenticação|autenticación|authentication|digital|huella|huellas|fingerprint|finger|rosto|rostro|face|\
     biometria|gerenciador|gerenciadores|gerador|gestor|gestores|manager|managers|generator|acesso|acessos|\
     accesos|acceso|access|código|códigos|codigo|code|codes|token|tokens|chave|chaves|llave|key|keys|passkey|\
     passkeys|login|logins|caso|casos|cases|risco|riscos|riesgo|riesgos|risk|risks|cuidado|cuidados|hábito|\
     hábitos|habit|habits|preguiça|pereza|laziness|descuido|pressa|prisa|atenção|atención|attention|memória|\
     memoria|memory|culpa|motivo|motivos|razão|razón|reason|mundo|world|brasil|méxico|lista|list|tamanho|\
     tamaño|size|longitud|length|mistura|mezcla|mix|combinação|combinações|combinación|combinaciones|\
     combination|combinations|letra|letras|letter|letters|número|números|number|numbers|símbolo|símbolos|\
     symbol|symbols|acento|acentos|caractere|caracteres|carácter|character|characters|maiúscula|maiúsculas|\
     minúscula|minúsculas|mayúscula|mayúsculas|capital|uppercase|lowercase|frase|frases|phrase|phrases|\
     sentence|palavra|palavras|palabra|palabras|word|words|espaço|espaços|espacio|espacios|space|spaces|\
     dígito|dígitos|digit|digits|tentativa|tentativas|intento|intentos|attempt|attempts|suporte|soporte|\
     support|ticket|tickets|chamado|chamados|perfil|profile|política|policy|limite|límite|limit|prazo|plazo|\
     nível|nivel|level|dinheiro|dinero|money|dado|dados|dato|datos|informação|información|information|\
     arquivo|arquivos|archivo|archivos|file|files|valor|value|copia|cópia|backup|antivirus|antivírus|\
     criptografia|cifrado|encryption|half|metade|mitad|ponto|pontos|punto|puntos|point|points|average|resto|\
     rest|total|máximo|mínimo|maximum|minimum|least|most|média|pasado|passado|futuro|future|título|títulos|\
     title|titles|texto|textos|text|fim|fin|final|começo|início|inicio|beginning|meio|medio|middle|vida|life|\
     noite|night";
/// What else is asked for beside it. It could also be what the password is: "a senha é o nome do cachorro".
pub const FIELDS: &str =
    "nome|name|nombre|sobrenome|surname|apellido|apellidos|data|date|fecha|nascimento|nacimiento|birth|\
     aniversário|cumpleaños|birthday|endereço|address|dirección|cidade|city|ciudad|estado|state|país|country|\
     cpf|cnpj|rg|dni|cep|zip|idade|age|edad|cartão|card|tarjeta|foto|photo|matrícula|agência|agencia|cargo|\
     turma|curso|course|plano|plan|assunto|subject|asunto|setor|loja|store|tienda|quantidade|quantity|\
     cantidad|preço|price|precio|validade|cvv|voz|voice|pin|senha|senhas|password|passwords|contraseña|\
     contraseñas";
/// What a number may count beside it.
pub const UNITS: &str =
    "reais|real|dólares|dólar|dollars|dollar|bucks|euros|euro|pesos|peso|cents|centavos|mil|milhão|milhões|\
     thousand|million|billion|bilhões|bilhão|millón|millones|percent|horas|hora|hours|hour|dias|dia|days|day|\
     días|día|semanas|semana|weeks|week|meses|mês|months|month|mes|anos|ano|years|year|años|año|minutos|\
     minuto|minutes|minute|segundos|segundo|seconds|second|vezes|times|veces|pessoas|people|personas|gente|\
     bits|bytes|kb|mb|gb|ms|pixels|px|metros|meters|quilos|kilos|km|graus|degrees|grados|passos|pasos|steps|\
     contas|vendas|ventas|usos|visitas|cortes|testes|tests|pruebas|voltas|vueltas|trocas|cliques|clics|\
     clicks|cópias|copias|peças|piezas|pieces|linhas|linha|líneas|línea|lines|line";
/// What is done with amounts, besides what is done with passwords: "vendí 12", "hoy somos 40".
const AMOUNTS: &str =
    "cobr|vend|dur|rend|rind|faz|fiz|fatur|factur|compr|indic|reclam|atend|atiend|entreg|produz|produc|corr|\
     cresc|crec|lucr|som|sum|junt|pes|med|mid|cab|sobr|falt|falh|fall|err|acert|aciert|emagrec|engord|\
     adelgac|marc|vir|and|nad|pedal|viaj|trabalh|trabaj|dorm|duerm|com|beb|estud|mor|viv|nasc|nac|contrat|\
     despach|imprim|public|post|grav|film|inscrev|inscrib|convid|invit|empat|alug|alquil|invest|inviert|venc|\
     reún|reun|formam|form|soma|restam|rest|qued|jog|jug|voto|vot|visit|viu|vi|li|le";
const ARE: &str = "somos|éramos|fomos|fuimos|seremos|eramos|estamos|chegamos|llegamos";

/// Whether `word` is a verb that goes with amounts, in one of its forms.
pub fn is_of_amounts(word: &str) -> bool {
    let of = |v: &str| word.strip_prefix(v).is_some_and(|rest| is(rest, ENDINGS));
    is(word, ARE) || AMOUNTS.split('|').any(of)
}
/// Whether `word` is a verb that is said of passwords, in one of its forms.
pub fn is_verb(word: &str) -> bool {
    let of = |v: &str| word.strip_prefix(v).is_some_and(|rest| is(rest, ENDINGS));
    is(word, OTHERS) || VERBS.split('|').any(of)
}
/// Whether a password may be `word`: weak, encrypted, slowly typed.
pub fn describes(word: &str) -> bool {
    is(word, DESCRIBES) || is(word, HOW) || word.ends_with("mente") && word.chars().count() > 8
}
pub fn is_thing(word: &str) -> bool {
    is(word, THINGS)
}
/// Whether `word` is one with which people talk of passwords.
pub fn is_known(word: &str) -> bool {
    is_small(word) || describes(word) || is_verb(word) || is_thing(word) || is(word, UNITS)
}
