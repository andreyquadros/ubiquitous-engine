//! Which icon goes with what is said.

use super::lexicon::Lang;
use super::quantity::Kind;
use super::words::Tok;

/// Words in the three languages, or how they begin when there is a `-` at the end, and the icon of what they
/// are about. The first that is found.
const ICONS: [(&str, &str); 44] = [
    (
        "lock",
        "senha|senhas|password-|contraseña-|segur-|secur-|proteg-|protec-|protect-",
    ),
    (
        "save",
        "salva|salvar|salve|salvem|salvo|save|saving|saved|guarda|guardar|guarde|guardem",
    ),
    (
        "trash-2",
        "apaga|apagar|apague|apaguem|apagou|delet-|exclu-|borra|borrar|borren|elimin-",
    ),
    (
        "wallet",
        "dinheiro|money|dinero|reais|salári-|salary|sueldo|preço|preços|price|prices|pricing|precio|precios|\
         custo|custos|custa|custam|custou|custar|cost|costs|costo|costos|cuesta|cuestan|pagar|paga|pagam|\
         pago|paguei|pagou|pay|pays|paid|payment-|gasta|gastar|gastam|gastei|gasto|gastos|gastou|spend|\
         spent|spending",
    ),
    ("piggy-bank", "econom-|poupa|poupar|poupança|ahorr-|savings"),
    (
        "credit-card",
        "cartão|cartões|tarjeta-|fatura-|parcela-|dívida|dívidas|deuda|deudas|debt|debts|juro|juros|loan-",
    ),
    (
        "shopping-cart",
        "compra|compras|comprar|compre|comprou|venda|vendas|vender|vende|vendeu|ventas|venta|loja|lojas|\
         shop|shopping|store|stores|tienda|tiendas|carrinho|sales",
    ),
    (
        "clock",
        "hora|horas|minuto|minutos|tempo|hour|hours|minute|minutes|time|tiempo|segundos|seconds",
    ),
    (
        "calendar",
        "dia|dias|data|datas|semana|semanas|mês|meses|ano|anos|calendári-|day|days|week|weeks|month|months|\
         year|years|día|días|año|años|fecha|prazo|prazos|deadline-|calendar",
    ),
    (
        "file-text",
        "arquivo-|document-|relatóri-|file|files|report|reports|archivo|archivos|informe|informes|texto|\
         text",
    ),
    ("folder", "pasta|pastas|folder-|carpeta-"),
    (
        "layers",
        "planilha-|tabela-|célula-|coluna-|spreadsheet-|sheet|sheets|table|tables|column|columns|tabla|\
         tablas|columna|columnas",
    ),
    (
        "code",
        "código|códigos|programa|programar|programação|program-|script-|função|code|function-|commit-|\
         variáve-|variable-",
    ),
    ("terminal", "comando-|terminal|command|commands"),
    ("mail", "email|emails|correo|correos"),
    (
        "smartphone",
        "celular|celulares|telefone-|phone|phones|teléfono-|móvil|móviles|whatsapp|zap",
    ),
    (
        "laptop",
        "computador-|computer|computers|notebook-|laptop-|ordenador-",
    ),
    (
        "wifi",
        "internet|wifi|rede|redes|network-|conexão|conexión|connection",
    ),
    (
        "globe",
        "site|sites|página|páginas|web|website|websites|mundo|world",
    ),
    (
        "search",
        "busca|buscar|busque|procura|procurar|procure|search-|pesquisa|pesquisar|pesquise|encontr-|find",
    ),
    (
        "camera",
        "foto|fotos|câmera|câmeras|photo-|camera|cameras|cámara|cámaras|imagem|imagens|image|images|imagen|\
         imágenes",
    ),
    (
        "video",
        "vídeo|vídeos|video|videos|gravar|gravação|gravei|record|recording",
    ),
    (
        "mic",
        "microfone-|microphone-|micrófono-|áudio|áudios|audio|voz|voice",
    ),
    (
        "graduation-cap",
        "prova|provas|exam|exams|examen|exámenes|vestibular|curso|cursos|course|courses|faculdade|formad-|\
         aprova-|professor-|teacher-|profesor-|aluno|alunos|students",
    ),
    (
        "book-open",
        "estuda|estudar|estudo|estude|estudos|study|studying|livro|livros|book|books|libro|libros|ler|\
         leitura|read|reading|leer",
    ),
    (
        "brain",
        "memória|memory|memoria|cérebro|brain|cerebro|pensa|pensar|think|thinking|piensa|lembra|lembrar|\
         remember|aprende|aprender|aprenda|learn|learning",
    ),
    (
        "sprout",
        "planta|plantas|plantar|plantio|plants|solo|soil|semente-|seed|seeds|semilla-|raiz|raízes|adubo|\
         calcário|safra|safras|colheita|milho|tierra|suelo|cosecha",
    ),
    ("droplet", "água|water|agua|chuva|chuvas|rain|lluvia|lluvias"),
    ("sun", "sol|sun|calor|heat"),
    (
        "utensils",
        "comida|food|receita-|recipe-|receta-|cozinha|cozinhar|cook|cooking|kitchen|cocina|cocinar|sabor|\
         sal|açúcar|azúcar|sugar|salt|bolo|bolos|massa",
    ),
    (
        "flame",
        "fogo|fire|fuego|quente|hot|caliente|queima|queimar|queimou|burn|burns",
    ),
    (
        "heart",
        "saúde|health|healthy|salud|coração|heart|corazón|amor|love",
    ),
    (
        "users",
        "pessoa|pessoas|people|gente|cliente|clientes|client|clients|customer|customers|equipe|time|team|\
         teams|equipo|turma|família|family|familia|personas",
    ),
    (
        "handshake",
        "acordo|acuerdo|negócio|negócios|negociar|negociação|negocio|deal|deals|parceiro|parceiros|parceria|\
         partner-|contrato|contratos|contract|contracts",
    ),
    ("house", "casa|casas|home|house|houses|hogar"),
    ("car", "carro|carros|car|cars|coche|coches|dirigir|drive|driving"),
    (
        "truck",
        "frete|entrega|entregas|entregar|deliver-|envío|envíos|shipping|transport-",
    ),
    (
        "tractor",
        "trator|tratores|tractor-|fazenda|fazendas|farm|farms|granja|roça",
    ),
    (
        "trending-up",
        "cresc-|aument-|subir|subiu|sobe|grow|grows|growing|growth|grew|increas-|crecer|creció|crece|lucro|\
         lucros|profit|profits|ganancia|ganancias|subió|sube",
    ),
    (
        "trending-down",
        "caiu|cair|cai|caíram|reduz|reduzir|reduziu|reduce|reducir|redujo|diminu-|dismin-|drop|drops|\
         dropped|decreas-|baja|bajó|bajar|perda|perdas|perder|perdeu|perde|pérdida|loss|losses|lose|lost|\
         pierde|fell|falls",
    ),
    (
        "trophy",
        "vencer|venceu|vence|win|wins|winning|won|ganar|campe-|champion-|melhor|melhores|best|mejor|mejores",
    ),
    ("target", "meta|metas|objetiv-|goal|goals|foco|focus|enfoque"),
    (
        "circle-x",
        "erro|erros|errado|errada|errar|error|errors|errores|mistake|mistakes|wrong|falha|falhas|falhar|\
         fail|fails|failed|failure|fallo|fallar",
    ),
    (
        "lightbulb",
        "ideia|ideias|idea|ideas|dica|dicas|tip|tips|truque|truques|trick|tricks|truco|trucos|segredo|\
         segredos|secret|secrets|secreto",
    ),
];
/// In which language a word is not what the icon is about: "o time de vendas", "solo vinieron 9".
const OTHERS: [(&str, &str, &str); 2] = [("pt", "clock", "time"), ("es", "sprout", "solo")];

/// Empty when nothing says what it is about: a wrong one is worse than none.
pub fn about(words: &[&Tok], lang: &Lang) -> &'static str {
    let is = |key: &str, w: &str| w.strip_suffix('-').map_or(key == w, |w| key.starts_with(w));
    let other = |icon: &str, key: &str| OTHERS.contains(&(lang.code, icon, key));
    let found = |icon: &str, list: &str| {
        let mut words = words.iter().filter(|t| !other(icon, &t.key));
        words.any(|t| list.split('|').any(|w| is(&t.key, w)))
    };
    ICONS.iter().find(|(i, l)| found(i, l)).map_or("", |i| i.0)
}
pub fn of_number(kind: Kind, words: &[&Tok], lang: &Lang) -> &'static str {
    match kind {
        Kind::Money => "wallet",
        Kind::Time => "clock",
        _ => about(words, lang),
    }
}
