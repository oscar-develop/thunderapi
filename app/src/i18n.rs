//! Interface texts and the active language.

use std::sync::atomic::{AtomicU8, Ordering};

use thunderapi_core::{Lang, Text};

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    let code = match lang {
        Lang::Es => 0,
        Lang::Ca => 1,
        Lang::En => 2,
    };
    LANG.store(code, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Ca,
        2 => Lang::En,
        _ => Lang::Es,
    }
}

/// Text in the active language.
pub fn tr(text: Text) -> &'static str {
    text.get(lang())
}

/// Number with a thousands separator (dot; comma in English).
pub fn number(value: usize) -> String {
    let separator = if lang() == Lang::En { ',' } else { '.' };
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// `3 collections`, `1 collection`.
pub fn count(value: usize, one: Text, many: Text) -> String {
    format!(
        "{} {}",
        number(value),
        tr(if value == 1 { one } else { many })
    )
}

macro_rules! texts {
    ($($(#[$attr:meta])* $name:ident = $es:literal, $ca:literal, $en:literal;)*) => {
        $($(#[$attr])* pub const $name: Text = Text::new($es, $ca, $en);)*
    };
}

texts! {
    ABOUT = "Acerca de", "Quant a", "About";
    ABOUT_BLURB = "Cliente de APIs nativo y rápido, con colecciones en YAML que puedes guardar en Git.", "Client d'APIs natiu i ràpid, amb col·leccions en YAML que pots desar a Git.", "A fast native API client, with YAML collections you can keep in Git.";
    ACCEPT = "Aceptar", "Accepta", "OK";
    ADDED = "añadido", "afegit", "added";
    ADD_ASSERTION = "Añadir aserción", "Afegeix una asserció", "Add assertion";
    ADD_CERTIFICATE = "Añadir certificado", "Afegeix un certificat", "Add certificate";
    ADD_FIELD = "Añadir campo", "Afegeix un camp", "Add field";
    ADD_HEADER = "Añadir cabecera", "Afegeix una capçalera", "Add header";
    ADD_PARAM = "Añadir parámetro", "Afegeix un paràmetre", "Add parameter";
    ADD_TO = "Añadir a", "Afegeix a", "Add to";
    ALL_COOKIES = "Todas las cookies guardadas…", "Totes les galetes desades…", "All the cookies kept…";
    ASK_HELP = "La petición los pide con {{?Pregunta}}. No se guardan en ningún archivo.", "La petició els demana amb {{?Pregunta}}. No es desen en cap fitxer.", "The request asks for them with {{?Question}}. They are not written to any file.";
    ASK_TITLE = "Datos para esta petición", "Dades per a aquesta petició", "Values for this request";
    BINARY = "Binario", "Binari", "Binary";
    BINARY_BODY = "Contenido binario", "Contingut binari", "Binary content";
    CLEAR_SEARCH = "Vaciar la búsqueda", "Buida la cerca", "Clear the search";
    CLEAR_SELECTION = "Quitar la selección", "Treu la selecció", "Clear selection";
    CLIENT_CERTS = "Certificados de cliente (mTLS)", "Certificats de client (mTLS)", "Client certificates (mTLS)";
    CLIENT_CERTS_HELP = "Archivos PEM. El servidor puede ser api.example.com, *.example.com o llevar el puerto. La clave puede estar en el mismo archivo.", "Fitxers PEM. El servidor pot ser api.example.com, *.example.com o portar el port. La clau pot ser al mateix fitxer.", "PEM files. The server may be api.example.com, *.example.com or have a port. The key may be in the same file.";
    CLIENT_CERT_FILE = "certificado.pem", "certificat.pem", "certificate.pem";
    CLIENT_CERT_KEY = "clave.pem", "clau.pem", "key.pem";
    COLLECTION_ONE = "colección", "col·lecció", "collection";
    COLLECTION_MANY = "colecciones", "col·leccions", "collections";
    CONNECT = "Conectar", "Connecta", "Connect";
    CONNECTED = "Conectado", "Connectat", "Connected";
    CONNECTING = "Conectando…", "Connectant…", "Connecting…";
    CONNECT_FIRST = "Primero conecta", "Primer connecta", "Connect first";
    COOKIES_HELP = "Las que han enviado los servidores desde que abriste la colección. Solo están en memoria.", "Les que han enviat els servidors des que vas obrir la col·lecció. Només són a la memòria.", "The ones servers have sent since the collection was opened. They are only in memory.";
    COPY_SUFFIX = "copia", "còpia", "copy";
    DELETE_ALL = "Borrar todas", "Esborra-les totes", "Delete all";
    DISCONNECT = "Desconectar", "Desconnecta", "Disconnect";
    DISCONNECTED = "Desconectado", "Desconnectat", "Disconnected";
    EDIT_AS_TABLE = "Editar como tabla", "Edita com a taula", "Edit as table";
    EDIT_AS_TEXT = "Editar como texto", "Edita com a text", "Edit as text";
    EDIT_AS_TEXT_HELP = "Una línea por fila, «nombre: valor». Con // delante, la fila está desactivada.", "Una línia per fila, «nom: valor». Amb // al davant, la fila està desactivada.", "One line per row, \"name: value\". With // before it, the row is off.";
    EVENT_MANY = "eventos", "esdeveniments", "events";
    EVENT_ONE = "evento", "esdeveniment", "event";
    EXPORT_REPORT = "Guardar el informe: nombres, resultados y tiempos, sin cabeceras ni cuerpos", "Desa l'informe: noms, resultats i temps, sense capçaleres ni cossos", "Save the report: names, results and times, without headers or bodies";
    FIELDS = "Campos", "Camps", "Fields";
    FILTER_HELP = "Filtra con JSONPath: $.items[*].id, $..name", "Filtra amb JSONPath: $.items[*].id, $..name", "Filter with JSONPath: $.items[*].id, $..name";
    FILTER_NOTHING = "La ruta no encuentra nada", "La ruta no troba res", "The path finds nothing";
    FOLDER = "Carpeta", "Carpeta", "Folder";
    FOLD_ALL = "Plegar todas", "Plega-les totes", "Collapse all";
    FORGET_SESSION_VARS = "Olvidar las de la sesión", "Oblida les de la sessió", "Forget the ones of this session";
    FORGET_SESSION_VARS_HELP = "Borra lo que han guardado los scripts en memoria; lo escrito en los archivos se queda.", "Esborra el que han desat els scripts a la memòria; el que és als fitxers es queda.", "Clears what scripts have kept in memory; what is written in the files stays.";
    FROM_COLLECTION = "Colección", "Col·lecció", "Collection";
    FROM_ENVIRONMENT = "Entorno", "Entorn", "Environment";
    FROM_ENVIRONMENT_SESSION = "Entorno, de un script (en memoria)", "Entorn, d'un script (a la memòria)", "Environment, from a script (in memory)";
    FROM_FOLDER = "Carpeta", "Carpeta", "Folder";
    FROM_GLOBAL = "Global (Ajustes)", "Global (Configuració)", "Global (Settings)";
    FROM_GLOBAL_SESSION = "Global, de un script", "Global, d'un script", "Global, from a script";
    FROM_REQUEST = "Petición", "Petició", "Request";
    FROM_RESPONSE = "De la respuesta", "De la resposta", "From the response";
    FROM_RUNTIME = "De un script (en memoria)", "D'un script (a la memòria)", "From a script (in memory)";
    FROM_SECRET = "Entorno, secreta", "Entorn, secreta", "Environment, secret";
    GLOBAL_VARS = "Variables globales", "Variables globals", "Global variables";
    GLOBAL_VARS_HELP = "Las ven todas las colecciones; cualquier otra variable con el mismo nombre gana. Se guardan en los ajustes sin cifrar: los secretos, en un entorno.", "Les veuen totes les col·leccions; qualsevol altra variable amb el mateix nom guanya. Es desen a la configuració sense xifrar: els secrets, en un entorn.", "Every collection sees them; any other variable with the same name wins. They are kept in the settings without encryption: put secrets in an environment.";
    GO_TO_REQUEST = "Ir a una petición: nombre, carpeta o URL", "Ves a una petició: nom, carpeta o URL", "Go to a request: name, folder or URL";
    HELP = "Ayuda", "Ajuda", "Help";
    HELP_INTRO = "Qué hace cada parte de la aplicación. Pulsa un tema para abrirlo.", "Què fa cada part de l'aplicació. Prem un tema per obrir-lo.", "What each part of the application does. Click a topic to open it.";
    HELP_SEARCH = "Buscar en la ayuda", "Cerca a l'ajuda", "Search the help";
    HISTORY_SAVED = "Recordar el historial al cerrar (sin cabeceras, cuerpos ni parámetros)", "Recorda l'historial en tancar (sense capçaleres, cossos ni paràmetres)", "Remember the history when closing (without headers, bodies or parameters)";
    KEEP_ALIVE = "Mantener viva", "Mantén viva", "Keep alive";
    KEEP_ALIVE_HELP = "Cada cuánto se manda un ping; 0 = nunca", "Cada quant s'envia un ping; 0 = mai", "How often a ping is sent; 0 = never";
    LINE = "Línea", "Línia", "Line";
    LINE_MANY = "líneas", "línies", "lines";
    LINE_ONE = "línea", "línia", "line";
    LOAD_DATA = "Cargar archivo…", "Carrega un fitxer…", "Load a file…";
    LOAD_DATA_FAILED = "No se ha podido leer el archivo", "No s'ha pogut llegir el fitxer", "The file could not be read";
    MESSAGE = "Mensaje", "Missatge", "Message";
    MESSAGES = "Mensajes", "Missatges", "Messages";
    MESSAGES_HELP = "Guarda aquí los mensajes que envías a menudo por esta conexión.", "Desa aquí els missatges que envies sovint per aquesta connexió.", "Keep here the messages you often send over this connection.";
    NEW_MESSAGE = "Nuevo mensaje", "Missatge nou", "New message";
    NEXT = "Siguiente", "Següent", "Next";
    NO_COOKIES_KEPT = "No hay cookies", "No hi ha galetes", "There are no cookies";
    NO_MESSAGES_YET = "Conecta para enviar y recibir mensajes", "Connecta per enviar i rebre missatges", "Connect to send and receive messages";
    NO_VALUE = "(sin valor)", "(sense valor)", "(no value)";
    OTHER_METHOD = "Otro…", "Un altre…", "Other…";
    PRETTIFY_FAILED = "No se puede formatear: falta o sobra algo", "No es pot formatar: hi falta o hi sobra alguna cosa", "It cannot be formatted: something is missing or left over";
    PREVIOUS = "Anterior", "Anterior", "Previous";
    REDIRECTS_DEFAULT_HELP = "Para las peticiones nuevas; cada una se cambia en su pestaña Ajustes.", "Per a les peticions noves; cadascuna es canvia a la pestanya Configuració.", "For new requests; each one is changed in its Settings tab.";
    ROW_MANY = "filas", "files", "rows";
    ROW_ONE = "fila", "fila", "row";
    SAVED_IN = "Guardado en", "Desat a", "Saved to";
    SAVE_BODY = "Guardar…", "Desa…", "Save…";
    SAVE_BODY_HELP = "Guarda el cuerpo de la respuesta en un archivo", "Desa el cos de la resposta en un fitxer", "Save the body of the response to a file";
    SCRIPT_CUT = "el script se acaba antes de cerrar algo: falta un paréntesis, una llave o una comilla", "l'script s'acaba abans de tancar alguna cosa: falta un parèntesi, una clau o una cometa", "the script ends before something is closed: a bracket or a quote is missing";
    SCRIPT_EXAMPLES = "Ejemplos", "Exemples", "Examples";
    SCRIPT_KEYS = "Ctrl+Espacio: sugerencias", "Ctrl+Espai: suggeriments", "Ctrl+Space: suggestions";
    SCRIPT_REFERENCE = "Qué puedo usar", "Què puc fer servir", "What can I use";
    SCRIPT_REFERENCE_HELP = "Haz clic para escribirlo en el script.", "Fes clic per escriure-ho a l'script.", "Click one to write it in the script.";
    SCRIPT_SEARCH = "Buscar: cookie, cabecera, token…", "Cerca: cookie, capçalera, token…", "Search: cookie, header, token…";
    SEARCH = "Buscar", "Cerca", "Search";
    SEARCH_RESPONSE = "Buscar en la respuesta (Ctrl+F)", "Cerca a la resposta (Ctrl+F)", "Search the response (Ctrl+F)";
    SEND_MESSAGE = "Enviar mensaje", "Envia el missatge", "Send message";
    SHORTCUT_FIND_REQUEST = "Ir a una petición", "Ves a una petició", "Go to a request";
    SHORTCUT_SEARCH_RESPONSE = "Buscar en la respuesta", "Cerca a la resposta", "Search the response";
    STREAM_STOPPED = "parada", "aturada", "stopped";
    UNFOLD_ALL = "Desplegar todas", "Desplega-les totes", "Expand all";
    MOVE_TO_FOLDER = "Mover a carpeta…", "Mou a una carpeta…", "Move to folder…";
    DROP_NO_FOLDER = "Suelta aquí para sacarla de la carpeta", "Deixa-la anar aquí per treure-la de la carpeta", "Drop here to take it out of its folder";
    FOLDERS = "Carpetas", "Carpetes", "Folders";
    FOLDER_RENAME = "Cambiar el nombre de la carpeta…", "Canvia el nom de la carpeta…", "Rename folder…";
    OUT_OF_FOLDER = "Sacar de la carpeta", "Treu de la carpeta", "Take out of the folder";
    NO_MATCHES = "No hay coincidencias", "No hi ha coincidències", "No matches";
    SELECT = "Seleccionar", "Selecciona", "Select";
    SELECT_ALL_COLLECTIONS = "Seleccionar todas", "Selecciona-les totes", "Select all";
    SELECTED_ONE = "seleccionada", "seleccionada", "selected";
    SELECTED_MANY = "seleccionadas", "seleccionades", "selected";
    SHORTCUT_PICK = "Seleccionar varias colecciones de la lista", "Selecciona diverses col·leccions de la llista", "Select several collections of the list";
    SHORTCUT_PICK_ALL = "Seleccionar todas las colecciones de la lista", "Selecciona totes les col·leccions de la llista", "Select every collection of the list";
    SHORTCUT_PICK_REMOVE = "Quitar de la lista las seleccionadas", "Treu de la llista les seleccionades", "Remove the selected ones from the list";
    TYPE_TO_SEARCH = "Escribe para buscar", "Escriu per cercar", "Type to search";
    ADD_VARIABLE = "Añadir variable", "Afegeix una variable", "Add variable";
    ALL_RELEASES = "Todas las versiones", "Totes les versions", "All releases";
    ALREADY_EXISTS = "Ya existe", "Ja existeix", "It already exists";
    APPEARANCE = "Aspecto", "Aspecte", "Appearance";
    APPLY_RULES = "Aplicar reglas", "Aplica les regles", "Apply rules";
    ASSERT = "Aserciones", "Assercions", "Assert";
    ASSERTIONS = "Aserciones", "Assercions", "Assertions";
    AS_BASIC = "Como cabecera Basic", "Com a capçalera Basic", "As a Basic header";
    ATTRIBUTES = "Atributos", "Atributs", "Attributes";
    AUTH = "Autenticación", "Autenticació", "Auth";
    AUTH_MODE = "Tipo", "Tipus", "Type";
    AUTH_UNSUPPORTED = "ThunderAPI aún no envía este tipo de autenticación; se guarda tal cual.", "ThunderAPI encara no envia aquest tipus d'autenticació; es desa tal com és.", "ThunderAPI doesn't send this kind of authentication yet; it is kept as it is.";
    AUTO_FETCH_TOKEN = "Pedir el token automáticamente", "Demana el token automàticament", "Fetch the token automatically";
    AUTO_REFRESH_TOKEN = "Renovar el token automáticamente", "Renova el token automàticament", "Refresh the token automatically";
    BAD_NAME = "Nombre no válido", "Nom no vàlid", "Invalid name";
    BAIL = "Parar en el primer fallo", "Atura't a la primera fallada", "Stop at the first failure";
    BODY = "Cuerpo", "Cos", "Body";
    BODY_HASH = "Incluir el hash del cuerpo", "Inclou el hash del cos", "Include the body hash";
    BODY_MODE = "Tipo de cuerpo", "Tipus de cos", "Body type";
    BROWSE = "Examinar…", "Navega…", "Browse…";
    CANCEL = "Cancelar", "Cancel·la", "Cancel";
    CAPTURE = "Capturar", "Captura", "Capture";
    CAPTURED = "Captura guardada:", "Captura desada:", "Capture saved:";
    CAPTURES = "Capturas", "Captures", "Captures";
    CAPTURE_FAILED = "No se ha podido guardar la captura", "No s'ha pogut desar la captura", "Could not save the capture";
    CAPTURE_HELP = "Guarda esta respuesta en tu equipo para compararla después (las cabeceras sensibles se ocultan)", "Desa aquesta resposta al teu equip per comparar-la després (les capçaleres sensibles s'amaguen)", "Saves this response on your computer to compare it later (sensitive headers are hidden)";
    CAPTURE_LIMIT = "Tamaño máximo del cuerpo", "Mida màxima del cos", "Largest body";
    CA_FILES = "Autoridades adicionales (archivos PEM, uno por línea)", "Autoritats addicionals (fitxers PEM, un per línia)", "Extra authorities (PEM files, one per line)";
    CERTIFICATES = "Certificados", "Certificats", "Certificates";
    CHANGED = "cambiado", "canviat", "changed";
    CHANGED_OUTSIDE = "El archivo ha cambiado fuera de ThunderAPI", "El fitxer ha canviat fora de ThunderAPI", "The file changed outside ThunderAPI";
    CHECKING = "Buscando…", "Cercant…", "Checking…";
    CHECK_FAILED = "No se ha podido comprobar", "No s'ha pogut comprovar", "Could not check";
    CHECK_NOW = "Buscar actualizaciones", "Cerca actualitzacions", "Check for updates";
    CHECK_UPDATES = "Buscar versiones nuevas al arrancar", "Cerca versions noves en arrencar", "Check for new versions on startup";
    CLEAR = "Vaciar", "Buida", "Clear";
    CLONE = "Clonar", "Clona", "Clone";
    CLOSE = "Cerrar", "Tanca", "Close";
    CLOSE_BUSY_BODY = "Esta colección tiene cambios sin guardar o peticiones en marcha.", "Aquesta col·lecció té canvis sense desar o peticions en marxa.", "This collection has unsaved changes or requests running.";
    CLOSE_TAB = "Cerrar la pestaña", "Tanca la pestanya", "Close the tab";
    CODE = "Código", "Codi", "Code";
    CODE_HELP = "Generado sin ejecutar nada. Los tokens de OAuth 2.0 no se incluyen.", "Generat sense executar res. Els tokens d'OAuth 2.0 no s'hi inclouen.", "Generated without running anything. OAuth 2.0 tokens are not included.";
    COLLECTIONS = "Colecciones", "Col·leccions", "Collections";
    COLLECTIONS_FOLDER = "Carpeta para colecciones nuevas", "Carpeta per a col·leccions noves", "Folder for new collections";
    COLLECTION_SETTINGS = "Ajustes de la colección", "Configuració de la col·lecció", "Collection settings";
    COMPARE = "Comparar", "Compara", "Compare";
    COMPARE_HELP = "Compara la misma petición en dos entornos, dos peticiones distintas o una respuesta guardada.", "Compara la mateixa petició en dos entorns, dues peticions diferents o una resposta desada.", "Compare the same request in two environments, two different requests or a saved response.";
    COMPARE_NOW = "Comparar", "Compara", "Compare";
    COMPARE_RULES = "Reglas", "Regles", "Rules";
    COMPARE_THIS = "Comparar…", "Compara…", "Compare…";
    CONFIRM_DELETE = "Pulsa otra vez para borrar", "Prem un altre cop per esborrar", "Click again to delete";
    CONFIRM_UNSAVED = "Preguntar antes de cerrar con cambios sin guardar", "Pregunta abans de tancar amb canvis sense desar", "Ask before closing with unsaved changes";
    CONSOLE = "Consola", "Consola", "Console";
    COOKIES = "Cookies", "Galetes", "Cookies";
    COPIED = "Copiada", "Copiada", "Copied";
    COPY = "Copiar", "Copia", "Copy";
    COPY_AS_CURL_MENU = "Copiar como cURL", "Copia com a cURL", "Copy as cURL";
    COPY_CURL = "Copiar como cURL", "Copia com a cURL", "Copy as cURL";
    COPY_ERROR = "Copiar el error", "Copia l'error", "Copy error";
    COPY_REPORT = "Copiar informe (JSON)", "Copia l'informe (JSON)", "Copy report (JSON)";
    CREATE = "Crear", "Crea", "Create";
    CREATE_FAILED = "No se ha podido crear la colección", "No s'ha pogut crear la col·lecció", "Could not create the collection";
    CURL_HELP = "Pega un comando cURL. Solo se lee: nunca se ejecuta.", "Enganxa una ordre cURL. Només es llegeix: mai no s'executa.", "Paste a cURL command. It is only read: never run.";
    DATA = "Datos", "Dades", "Data";
    DATA_HELP = "CSV con cabecera o una lista JSON; una fila por iteración, sus columnas son variables.", "CSV amb capçalera o una llista JSON; una fila per iteració, les columnes són variables.", "CSV with a header row or a JSON list; one row per iteration, its columns are variables.";
    DELAY = "Pausa entre peticiones", "Pausa entre peticions", "Delay between requests";
    DELETE = "Borrar", "Esborra", "Delete";
    DELETE_BODY = "Se borrará", "S'esborrarà", "This deletes";
    DELETE_FILES_HELP = "Se borran sus archivos del disco. Si la colección está en Git, puedes recuperarlos desde allí.", "S'esborren els fitxers del disc. Si la col·lecció és a Git, els pots recuperar des d'allà.", "Its files are deleted from the disk. If the collection is in Git, you can get them back from there.";
    DIFFERENCES = "diferencias", "diferències", "differences";
    DISCARD = "Descartar", "Descarta", "Discard";
    DOCS = "Docs", "Docs", "Docs";
    DOCS_HINT = "Documentación en Markdown", "Documentació en Markdown", "Documentation in Markdown";
    DOMAIN = "Dominio", "Domini", "Domain";
    DOWNLOADING = "Descargando…", "Descarregant…", "Downloading…";
    DUPLICATE = "Duplicar", "Duplica", "Duplicate";
    EDITOR = "Editor", "Editor", "Editor";
    EDITOR_HINT = "vacío = el programa del sistema (p. ej. code -g)", "buit = el programa del sistema (p. ex. code -g)", "empty = the system's program (e.g. code -g)";
    EMPTY_BODY = "Respuesta sin cuerpo", "Resposta sense cos", "No body in the response";
    EMPTY_COLLECTION = "La colección está vacía. Crea una petición con el botón +.", "La col·lecció és buida. Crea una petició amb el botó +.", "The collection is empty. Create a request with the + button.";
    ENCODE_URL = "URL", "URL", "URL";
    ENCODE_URL_HELP = "Codificar la URL (espacios, acentos…)", "Codifica la URL (espais, accents…)", "Encode the URL (spaces, accents…)";
    ENVIRONMENTS = "Entornos", "Entorns", "Environments";
    ENVIRONMENTS_LOWER = "entornos", "entorns", "environments";
    ERROR = "Error", "Error", "Error";
    EXPIRED = "caducado", "caducat", "expired";
    EXPRESSION = "Expresión", "Expressió", "Expression";
    EXTENDS = "Hereda de", "Hereta de", "Extends";
    FAILED = "fallidas", "fallides", "failed";
    FAILED_ONLY = "Solo las fallidas", "Només les fallides", "Failed only";
    FILE = "Archivo", "Fitxer", "File";
    FILE_BODY_HELP = "Se envía el archivo marcado tal cual, como cuerpo.", "S'envia el fitxer marcat tal com és, com a cos.", "The marked file is sent as it is, as the body.";
    FILTER_REQUESTS = "Filtrar peticiones", "Filtra peticions", "Filter requests";
    FIRST_BYTE = "Primer byte", "Primer byte", "First byte";
    FOLDERS_LOWER = "carpetas", "carpetes", "folders";
    FOLDER_SETTINGS = "Ajustes de la carpeta", "Configuració de la carpeta", "Folder settings";
    FOLLOW_REDIRECTS = "Seguir redirecciones", "Segueix les redireccions", "Follow redirects";
    FORGET_TOKEN = "Olvidar token", "Oblida el token", "Forget token";
    FORMAT = "Formato", "Format", "Format";
    FORWARD_AUTH = "Mantener la autenticación al redirigir a otro servidor", "Mantén l'autenticació en redirigir a un altre servidor", "Keep the authentication when redirected to another host";
    FROM_CURL = "Nueva desde cURL…", "Nova des de cURL…", "New from cURL…";
    GENERAL = "General", "General", "General";
    GET_TOKEN = "Obtener token", "Obtén el token", "Get token";
    GOT = "llegó", "ha arribat", "got";
    GRANT_TYPE = "Flujo", "Flux", "Grant type";
    HEADERS = "Cabeceras", "Capçaleres", "Headers";
    HISTORY = "Historial", "Historial", "History";
    HISTORY_BODIES = "Guardar también los cuerpos", "Desa també els cossos", "Keep the bodies too";
    HISTORY_HELP = "Las respuestas solo están en memoria; las cabeceras sensibles se ocultan.", "Les respostes només són a la memòria; les capçaleres sensibles s'amaguen.", "Responses are only in memory; sensitive headers are hidden.";
    HISTORY_LIMIT = "Peticiones guardadas", "Peticions desades", "Requests kept";
    IGNORE_CASE = "Ignorar mayúsculas", "Ignora les majúscules", "Ignore case";
    IGNORE_HEADERS = "Cabeceras que no cuentan", "Capçaleres que no compten", "Headers that don't count";
    IGNORE_ORDER = "Ignorar el orden de las listas", "Ignora l'ordre de les llistes", "Ignore the order of lists";
    IGNORE_PATHS = "Rutas JSON que no cuentan", "Rutes JSON que no compten", "JSON paths that don't count";
    IGNORE_SPACES = "Ignorar espacios", "Ignora els espais", "Ignore spaces";
    IMPORT = "Importar", "Importa", "Import";
    IMPORT_COLLECTION = "Importar", "Importa", "Import";
    IMPORT_FAILED = "No se ha podido importar", "No s'ha pogut importar", "Could not import";
    IMPORT_HELP = "Postman, Insomnia, OpenAPI/Swagger, HAR, cURL o .http", "Postman, Insomnia, OpenAPI/Swagger, HAR, cURL o .http", "Postman, Insomnia, OpenAPI/Swagger, HAR, cURL or .http";
    IMPORT_SAFE = "No se ejecuta nada de lo importado. Los valores secretos van al llavero del sistema.", "No s'executa res del que s'importa. Els valors secrets van al clauer del sistema.", "Nothing imported is run. Secret values go to the system keyring.";
    IMPORT_WARNINGS = "Lo que no se ha podido traer:", "El que no s'ha pogut portar:", "What could not be brought over:";
    INFO = "Información", "Informació", "Info";
    INHERIT = "Heredar", "Hereta", "Inherit";
    INHERITED_HEADERS = "Heredadas", "Heretades", "Inherited";
    INHERITS_FROM = "Hereda de", "Hereta de", "Inherits from";
    INHERIT_HELP = "Usa la autenticación de la carpeta o de la colección.", "Fa servir l'autenticació de la carpeta o de la col·lecció.", "Uses the folder's or the collection's authentication.";
    INHERIT_HELP_FOLDER = "Todas las peticiones de dentro heredan esto.", "Totes les peticions de dins hereten això.", "Every request inside inherits this.";
    INHERIT_PARENT_HELP = "Usa la autenticación de la carpeta superior o de la colección.", "Fa servir l'autenticació de la carpeta superior o de la col·lecció.", "Uses the parent folder's or the collection's authentication.";
    IN_BODY = "En el cuerpo", "Al cos", "In the body";
    ITERATION = "iteración", "iteració", "iteration";
    ITERATIONS = "Iteraciones", "Iteracions", "Iterations";
    KEEP_DEFAULT_CA = "Mantener también las autoridades del sistema", "Mantén també les autoritats del sistema", "Keep the system's authorities too";
    KEY = "Clave", "Clau", "Key";
    KIND = "Tipo", "Tipus", "Kind";
    LANGUAGE = "Idioma", "Idioma", "Language";
    LAYOUT_BELOW = "Debajo", "A sota", "Below";
    LAYOUT_RIGHT = "A la derecha", "A la dreta", "On the right";
    LEFT = "Izquierda", "Esquerra", "Left";
    LEGACY_BRUNO = "Colección en el formato .bru antiguo", "Col·lecció en l'antic format .bru", "Collection in the old .bru format";
    LEGACY_BRUNO_HINT = "ThunderAPI usa el formato YAML de Bruno (OpenCollection). Ábrela en Bruno y conviértela a YAML, o expórtala, y ábrela aquí.", "ThunderAPI fa servir el format YAML de Bruno (OpenCollection). Obre-la a Bruno i converteix-la a YAML, o exporta-la, i obre-la aquí.", "ThunderAPI uses Bruno's YAML format (OpenCollection). Open it in Bruno and convert it to YAML, or export it, then open it here.";
    LICENSE_LINE = "Código abierto con licencia MIT o Apache 2.0", "Codi obert amb llicència MIT o Apache 2.0", "Open source under the MIT or Apache 2.0 license";
    LIMITS = "Límites", "Límits", "Limits";
    LOCATION = "Ubicación", "Ubicació", "Location";
    MAX = "máx.", "màx.", "max";
    MAX_BODY = "Cuerpo máximo de la respuesta", "Cos màxim de la resposta", "Largest response body";
    MISSING_VARS = "Variables sin valor:", "Variables sense valor:", "Variables without a value:";
    MOVE = "Mover", "Mou", "Move";
    MOVE_DOWN = "Bajar", "Baixa", "Move down";
    MOVE_TO = "Mover a…", "Mou a…", "Move to…";
    MOVE_UP = "Subir", "Puja", "Move up";
    NAME = "Nombre", "Nom", "Name";
    NETWORK = "Red", "Xarxa", "Network";
    NEW_COLLECTION = "Nueva colección", "Col·lecció nova", "New collection";
    NEW_ENVIRONMENT = "Nuevo entorno", "Entorn nou", "New environment";
    NEW_ENVIRONMENT_NAME = "Entorno", "Entorn", "Environment";
    NEW_FOLDER = "Nueva carpeta", "Carpeta nova", "New folder";
    NEW_REQUEST = "Nueva petición", "Petició nova", "New request";
    NEW_VERSION = "Versión nueva", "Versió nova", "New version";
    NOT_A_COLLECTION = "No es una colección", "No és una col·lecció", "Not a collection";
    NOT_SENT = "No se ha enviado nada", "No s'ha enviat res", "Nothing was sent";
    NOT_SUPPORTED_YET = "Este tipo de petición aún no se puede enviar desde ThunderAPI; se conserva tal cual.", "Aquest tipus de petició encara no es pot enviar des de ThunderAPI; es conserva tal com és.", "This kind of request can't be sent from ThunderAPI yet; it is kept as it is.";
    NO_AUTH = "Sin autenticación", "Sense autenticació", "No auth";
    NO_AUTH_HELP = "La petición se envía sin autenticación.", "La petició s'envia sense autenticació.", "The request is sent without authentication.";
    NO_BODY = "Sin cuerpo", "Sense cos", "No body";
    NO_BODY_HELP = "Esta petición no envía cuerpo.", "Aquesta petició no envia cos.", "This request sends no body.";
    NO_CAPTURES = "No hay capturas. Pulsa «Capturar» en una respuesta.", "No hi ha captures. Prem «Captura» en una resposta.", "No captures yet. Press \"Capture\" on a response.";
    NO_COLLECTIONS = "Aún no hay colecciones", "Encara no hi ha col·leccions", "No collections yet";
    NO_COLLECTIONS_HELP = "Crea una, abre una carpeta de Bruno (YAML) o importa de Postman, Insomnia u OpenAPI.", "Crea'n una, obre una carpeta de Bruno (YAML) o importa de Postman, Insomnia o OpenAPI.", "Create one, open a Bruno (YAML) folder or import from Postman, Insomnia or OpenAPI.";
    NO_COOKIES = "La respuesta no trae cookies", "La resposta no porta galetes", "The response sets no cookies";
    NO_ENVIRONMENT = "Sin entorno", "Sense entorn", "No environment";
    NO_ENVIRONMENTS = "No hay entornos. Crea uno.", "No hi ha entorns. Crea'n un.", "No environments. Create one.";
    NO_FILE = "Ningún archivo", "Cap fitxer", "No file";
    NO_HISTORY = "Aún no has enviado peticiones.", "Encara no has enviat peticions.", "No requests sent yet.";
    NO_RESPONSE_YET = "Envía la petición para ver la respuesta", "Envia la petició per veure'n la resposta", "Send the request to see the response";
    NO_TESTS = "Sin tests ni aserciones", "Sense tests ni assercions", "No tests or assertions";
    NO_TOKEN = "No hay token", "No hi ha token", "No token";
    NUMBER_TOLERANCE = "Tolerancia numérica", "Tolerància numèrica", "Number tolerance";
    OMIT_HEADERS = "No enviar estas cabeceras", "No enviïs aquestes capçaleres", "Don't send these headers";
    OPEN = "Abrir", "Obre", "Open";
    OPEN_ANOTHER_REPO = "Abrir otra colección", "Obre una altra col·lecció", "Open another collection";
    OPEN_COLLECTION = "Abrir colección", "Obre una col·lecció", "Open collection";
    OPEN_FAILED = "No se ha podido abrir la colección", "No s'ha pogut obrir la col·lecció", "Could not open the collection";
    OPEN_GITHUB = "ThunderAPI en GitHub", "ThunderAPI a GitHub", "ThunderAPI on GitHub";
    OPEN_NOW = "abierta", "oberta", "open";
    OPERATOR = "Operador", "Operador", "Operator";
    PARAMS = "Parámetros", "Paràmetres", "Params";
    PASSED = "correctas", "correctes", "passed";
    PASSWORD = "Contraseña", "Contrasenya", "Password";
    PASTE_CURL_HINT = "También puedes pegar un comando cURL en la URL.", "També pots enganxar una ordre cURL a la URL.", "You can also paste a cURL command as the URL.";
    PATH_PARAMS = "Parámetros de ruta", "Paràmetres de ruta", "Path parameters";
    PATH_PARAMS_HELP = "Escribe :nombre en la URL (p. ej. /users/:id) para añadir uno.", "Escriu :nom a la URL (p. ex. /users/:id) per afegir-ne un.", "Write :name in the URL (e.g. /users/:id) to add one.";
    PERF = "Rendimiento", "Rendiment", "Performance";
    PERF_CONTINUOUS = "Redibujar sin parar", "Redibuixa sense parar", "Redraw continuously";
    PICK_A_REQUEST = "Elige una petición en el árbol o crea una nueva.", "Tria una petició a l'arbre o crea'n una de nova.", "Pick a request in the tree or create a new one.";
    PICK_CAPTURE = "Elige una captura", "Tria una captura", "Pick a capture";
    PICK_FILE = "Elegir archivo…", "Tria un fitxer…", "Pick file…";
    PICK_REQUEST = "Elige una petición", "Tria una petició", "Pick a request";
    POST_RESPONSE = "Después de la respuesta", "Després de la resposta", "Post response";
    POST_RESPONSE_VARS = "Después de la respuesta", "Després de la resposta", "Post response";
    PREPARE_FAILED = "No se ha podido preparar la petición", "No s'ha pogut preparar la petició", "Could not prepare the request";
    PRETTIFY = "Formatear", "Formata", "Prettify";
    PRETTY = "Formateado", "Formatat", "Pretty";
    PRETTY_LIMIT = "Formatear cuerpos hasta", "Formata cossos fins a", "Prettify bodies up to";
    PRE_REQUEST = "Antes de la petición", "Abans de la petició", "Pre request";
    PRE_REQUEST_VARS = "Antes de la petición", "Abans de la petició", "Pre request";
    PROTOCOL = "Protocolo", "Protocol", "Protocol";
    PROXY = "Proxy", "Proxy", "Proxy";
    QUERY = "Consulta", "Consulta", "Query";
    QUERY_PARAMS = "Parámetros de consulta", "Paràmetres de consulta", "Query parameters";
    QUIT = "Salir", "Surt", "Quit";
    QUIT_BUSY_BODY = "Hay cambios sin guardar o peticiones en marcha. Si sales, se perderán.", "Hi ha canvis sense desar o peticions en marxa. Si surts, es perdran.", "There are unsaved changes or requests running. Quitting loses them.";
    RAW = "Sin formato", "Sense format", "Raw";
    REDACT_HEADERS = "Cabeceras que se ocultan", "Capçaleres que s'amaguen", "Hidden headers";
    REDACT_HELP = "En el historial y las capturas, además de Authorization, Cookie, Set-Cookie y otras habituales.", "A l'historial i a les captures, a més d'Authorization, Cookie, Set-Cookie i altres habituals.", "In the history and captures, besides Authorization, Cookie, Set-Cookie and other usual ones.";
    REDIRECTS = "Redirecciones", "Redireccions", "Redirects";
    REFRESH_CAPTURES = "Actualizar capturas", "Actualitza les captures", "Refresh captures";
    REMOTE_ADDRESS = "Dirección remota", "Adreça remota", "Remote address";
    REMOVED = "quitado", "tret", "removed";
    REMOVE_COLLECTIONS = "¿Quitar estas colecciones de la lista?", "Vols treure aquestes col·leccions de la llista?", "Remove these collections from the list?";
    REMOVE_COLLECTIONS_BODY = "Sus archivos se quedan donde están.", "Els seus fitxers es queden on són.", "Their files stay where they are.";
    REMOVE_FROM_LIST = "Quitar de la lista", "Treu de la llista", "Remove from the list";
    RENAME = "Renombrar", "Canvia el nom", "Rename";
    REPORT_ISSUE = "Informar de un problema", "Informa d'un problema", "Report a problem";
    REQUESTS = "Peticiones", "Peticions", "Requests";
    REQUESTS_LOWER = "peticiones", "peticions", "requests";
    REQUESTS_RUNNING = "Hay peticiones en marcha", "Hi ha peticions en marxa", "Requests are running";
    REQUEST_BODY = "Cuerpo enviado", "Cos enviat", "Body sent";
    REQUEST_FAILED = "Error", "Error", "Failed";
    RESPONSE_LAYOUT = "Respuesta", "Resposta", "Response";
    RESPONSE_VARS_HELP = "Variables que se toman de la respuesta, como res.body.token o res.headers['x-id'].", "Variables que es prenen de la resposta, com res.body.token o res.headers['x-id'].", "Variables taken from the response, like res.body.token or res.headers['x-id'].";
    RIGHT = "Derecha", "Dreta", "Right";
    RUN = "Ejecutar", "Executa", "Run";
    RUNNER = "Runner", "Runner", "Runner";
    RUNNING = "en marcha", "en marxa", "running";
    RUN_COLLECTION = "Ejecutar la colección", "Executa la col·lecció", "Run the collection";
    RUN_FAILED = "No se ha podido ejecutar", "No s'ha pogut executar", "Could not run";
    RUN_OPTIONS = "Opciones", "Opcions", "Options";
    SAME = "Iguales", "Iguals", "The same";
    SAME_BODY = "Mismo cuerpo", "El mateix cos", "Same body";
    SAVE = "Guardar", "Desa", "Save";
    SAVED_CAPTURE = "Captura guardada", "Captura desada", "Saved capture";
    SAVE_AND_CLOSE = "Guardar y cerrar", "Desa i tanca", "Save and close";
    SAVE_FAILED = "No se ha podido guardar", "No s'ha pogut desar", "Could not save";
    SCRIPT = "Script", "Script", "Script";
    SCRIPTS = "Scripts", "Scripts", "Scripts";
    SCRIPTS_PRIVACY = "Scripts y privacidad", "Scripts i privadesa", "Scripts and privacy";
    SCRIPT_HELP = "JavaScript con la API de Bruno: req, res, bru, test, expect. Corre aislado, sin acceso a archivos ni comandos.", "JavaScript amb l'API de Bruno: req, res, bru, test, expect. S'executa aïllat, sense accés a fitxers ni ordres.", "JavaScript with Bruno's API: req, res, bru, test, expect. It runs isolated, with no access to files or commands.";
    SCRIPT_NETWORK = "Los scripts pueden enviar peticiones (bru.sendRequest, bru.runRequest)", "Els scripts poden enviar peticions (bru.sendRequest, bru.runRequest)", "Scripts may send requests (bru.sendRequest, bru.runRequest)";
    SCRIPT_SANDBOX_HELP = "Los scripts nunca leen archivos ni ejecutan comandos del sistema.", "Els scripts mai no llegeixen fitxers ni executen ordres del sistema.", "Scripts never read files or run commands of the system.";
    SCRIPT_TIMEOUT = "Tiempo máximo", "Temps màxim", "Time limit";
    SEARCH_COLLECTIONS = "Buscar colecciones", "Cerca col·leccions", "Search collections";
    SECRET = "Secreto", "Secret", "Secret";
    SECRETS_HELP = "Los valores secretos se guardan en el llavero de Windows, nunca en los archivos YAML.", "Els valors secrets es desen al clauer de Windows, mai als fitxers YAML.", "Secret values are kept in the Windows keyring, never in the YAML files.";
    SECRET_HELP = "Guardar el valor en el llavero del sistema, no en el archivo", "Desa el valor al clauer del sistema, no al fitxer", "Keep the value in the system keyring, not in the file";
    SECRET_HINT = "valor secreto", "valor secret", "secret value";
    SEND = "Enviar", "Envia", "Send";
    SENDING = "Enviando…", "Enviant…", "Sending…";
    SEND_CREDENTIALS = "Enviar credenciales", "Envia les credencials", "Send credentials";
    SEND_NOW = "Enviar ahora", "Envia ara", "Send now";
    SETTINGS = "Ajustes", "Configuració", "Settings";
    SETTINGS_SAVED_HELP = "Los cambios se guardan solos.", "Els canvis es desen sols.", "Changes are saved on their own.";
    SHORTCUTS = "Atajos de teclado", "Dreceres de teclat", "Keyboard shortcuts";
    SHORTCUT_CLOSE_TAB = "Cerrar la pestaña", "Tanca la pestanya", "Close the tab";
    SHORTCUT_HELP = "Esta lista", "Aquesta llista", "This list";
    SHORTCUT_HOME = "Lista de colecciones", "Llista de col·leccions", "Collection list";
    SHORTCUT_IMPORT = "Importar una colección", "Importa una col·lecció", "Import a collection";
    SHORTCUT_NEW_REQUEST = "Nueva petición", "Petició nova", "New request";
    SHORTCUT_OPEN = "Abrir una colección", "Obre una col·lecció", "Open a collection";
    SHORTCUT_PERF = "Medidor de rendimiento", "Mesurador de rendiment", "Performance meter";
    SHORTCUT_SAVE = "Guardar", "Desa", "Save";
    SHORTCUT_SEND = "Enviar la petición", "Envia la petició", "Send the request";
    SHORTCUT_SETTINGS = "Ajustes", "Configuració", "Settings";
    SHORTCUT_TABS = "Petición siguiente o anterior", "Petició següent o anterior", "Next or previous request";
    SHOW_IN_FOLDER = "Mostrar en la carpeta", "Mostra a la carpeta", "Show in folder";
    OPEN_IN_EDITOR = "Abrir en el editor", "Obre a l'editor", "Open in the editor";
    SIGNATURE = "Firma", "Signatura", "Signature";
    SKIPPED = "Saltada", "Saltada", "Skipped";
    SKIPPED_MANY = "saltadas", "saltades", "skipped";
    STATUS = "Estado", "Estat", "Status";
    STOP = "Parar", "Atura", "Stop";
    STOPPED = "Parado antes de terminar", "Aturat abans d'acabar", "Stopped before the end";
    STORAGE_DIED = "Se ha parado el guardado de la configuración", "S'ha aturat el desament de la configuració", "Saving the settings stopped working";
    STORE_COOKIES = "Guardar las cookies que envían los servidores y devolverlas", "Desa les galetes que envien els servidors i torna-les", "Keep the cookies servers send and send them back";
    SYSTEM_PROXY = "Usar el proxy del sistema (HTTP_PROXY, HTTPS_PROXY, NO_PROXY)", "Fes servir el proxy del sistema (HTTP_PROXY, HTTPS_PROXY, NO_PROXY)", "Use the system proxy (HTTP_PROXY, HTTPS_PROXY, NO_PROXY)";
    TAGS = "Etiquetas", "Etiquetes", "Tags";
    TAGS_EXCLUDE = "Excluir etiquetas", "Exclou etiquetes", "Exclude tags";
    TAGS_INCLUDE = "Solo con etiquetas", "Només amb etiquetes", "Only with tags";
    TESTS = "Tests", "Tests", "Tests";
    TESTS_HELP = "test('nombre', () => { expect(res.status).to.equal(200); })", "test('nom', () => { expect(res.status).to.equal(200); })", "test('name', () => { expect(res.status).to.equal(200); })";
    TEXT = "Texto", "Text", "Text";
    THEME = "Tema", "Tema", "Theme";
    THEME_DARK = "Oscuro", "Fosc", "Dark";
    THEME_LIGHT = "Claro", "Clar", "Light";
    THEME_SYSTEM = "Según el sistema", "Segons el sistema", "System";
    THE_COLLECTION = "la colección", "la col·lecció", "the collection";
    THE_FOLDER = "la carpeta", "la carpeta", "the folder";
    TIME = "Tiempo", "Temps", "Time";
    TIMELINE = "Cronología", "Cronologia", "Timeline";
    TIMEOUT = "Tiempo máximo", "Temps màxim", "Timeout";
    TIME_THRESHOLD = "Avisar si el tiempo difiere más de", "Avisa si el temps difereix més de", "Report time differences above";
    TLS_OFF = "Certificados TLS sin comprobar", "Certificats TLS sense comprovar", "TLS certificates not checked";
    TLS_OFF_HELP = "Cualquiera en la red podría hacerse pasar por el servidor. Actívalo en Ajustes > Red.", "Qualsevol a la xarxa podria fer-se passar pel servidor. Activa-ho a Configuració > Xarxa.", "Anyone on the network could pretend to be the server. Turn it on in Settings > Network.";
    TOKEN = "Token", "Token", "Token";
    TOKEN_FAILED = "No se ha podido obtener el token", "No s'ha pogut obtenir el token", "Could not get the token";
    TOKEN_ID = "Id de las credenciales", "Id de les credencials", "Credentials id";
    TOKEN_MEMORY = "Los tokens solo se guardan en memoria mientras ThunderAPI está abierto.", "Els tokens només es desen a la memòria mentre ThunderAPI és obert.", "Tokens are only kept in memory while ThunderAPI is open.";
    TOKEN_PREFIX = "Prefijo de la cabecera", "Prefix de la capçalera", "Header prefix";
    TOKEN_RECEIVED = "Token recibido", "Token rebut", "Token received";
    TOTAL_TIME = "Tiempo total", "Temps total", "Total time";
    TRUNCATED = "cortado", "tallat", "cut";
    TYPE_CHANGED = "otro tipo", "un altre tipus", "type changed";
    UNREADABLE_FILES = "Archivos que no se han podido leer:", "Fitxers que no s'han pogut llegir:", "Files that could not be read:";
    UNSAVED = "sin guardar", "sense desar", "unsaved";
    UNSAVED_BODY = "tiene cambios sin guardar.", "té canvis sense desar.", "has unsaved changes.";
    UNSAVED_CHANGES = "Cambios sin guardar", "Canvis sense desar", "Unsaved changes";
    UNSAVED_IN = "Cambios sin guardar en:", "Canvis sense desar a:", "Unsaved changes in:";
    UPDATES = "Versiones", "Versions", "Updates";
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NO_FILE_CHOOSER = "No se puede abrir la ventana para elegir archivos", "No es pot obrir la finestra per triar fitxers", "The window to choose files cannot be opened";
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NO_FILE_CHOOSER_HELP = "Al sistema le falta el programa que la muestra. En Ubuntu, Debian y WSL se instala así:", "Al sistema li falta el programa que la mostra. A Ubuntu, Debian i WSL s'instal·la així:", "The system lacks the program that shows it. On Ubuntu, Debian and WSL it is installed like this:";
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NOTHING_TO_OPEN_WITH = "No hay ningún programa para abrirlo", "No hi ha cap programa per obrir-ho", "There is no program to open it with";
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    OPEN_FAILED_HELP = "El sistema no tiene con qué abrirlo. Puedes copiar la dirección y abrirla tú.", "El sistema no té amb què obrir-ho. Pots copiar l'adreça i obrir-la tu.", "The system has nothing to open it with. You can copy the address and open it yourself.";
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    OPEN_FAILED_OUTSIDE = "No se ha podido abrir", "No s'ha pogut obrir", "It could not be opened";
    UPDATE_ENTER = "No se ha podido instalar. Pulsa Intro para cerrar.", "No s'ha pogut instal·lar. Prem Retorn per tancar.", "It could not be installed. Press Enter to close.";
    UPDATE_NOT_ALLOWED = "No se ha llegado a instalar. Vuelve a intentarlo, o hazlo tú en una terminal.", "No s'ha arribat a instal·lar. Torna-ho a provar, o fes-ho tu en un terminal.", "It was not installed. Try again, or do it yourself in a terminal.";
    UPDATE_PASSWORD = "Escribe tu contraseña en la ventana que se ha abierto para instalarla.", "Escriu la teva contrasenya a la finestra que s'ha obert per instal·lar-la.", "Type your password in the window that has opened to install it.";
    UPDATE_DOWNLOAD = "Descargar", "Descarrega", "Download";
    UPDATE_FAILED = "No se ha podido actualizar", "No s'ha pogut actualitzar", "Could not update";
    UPDATE_INSTALLING = "Instalando: ThunderAPI se cerrará y volverá a abrirse", "Instal·lant: ThunderAPI es tancarà i es tornarà a obrir", "Installing: ThunderAPI will close and open again";
    UPDATE_LATER = "Más tarde", "Més tard", "Later";
    UPDATE_MANUAL = "Esta copia no viene del instalador: descarga la versión nueva desde la web.", "Aquesta còpia no ve de l'instal·lador: descarrega la versió nova des del web.", "This copy didn't come from the installer: download the new version from the website.";
    UPDATE_NOTES = "Novedades", "Novetats", "What's new";
    UPDATE_NOW = "Actualizar ahora", "Actualitza ara", "Update now";
    UPDATE_SKIP = "Saltar esta versión", "Salta aquesta versió", "Skip this version";
    UPDATE_TITLE = "Hay una versión nueva", "Hi ha una versió nova", "A new version is available";
    UPDATE_YOU_HAVE = "Tienes la versión", "Tens la versió", "You have version";
    UP_TO_DATE = "Tienes la última versión", "Tens la darrera versió", "You have the latest version";
    URL_HINT = "https://api.example.com/users o {{baseUrl}}/users", "https://api.example.com/users o {{baseUrl}}/users", "https://api.example.com/users or {{baseUrl}}/users";
    USERNAME = "Usuario", "Usuari", "Username";
    USE_DEFAULT = "El de los ajustes", "El de la configuració", "From the settings";
    VALUE = "Valor", "Valor", "Value";
    VARIABLES = "Variables", "Variables", "Variables";
    VARIABLES_IN_USE = "Variables en uso", "Variables en ús", "Variables in use";
    VARIABLES_IN_USE_HELP = "Las que ve la petición abierta, con el valor que gana y de dónde sale.", "Les que veu la petició oberta, amb el valor que guanya i d'on surt.", "The ones the open request sees, with the value that wins and where it comes from.";
    VARS = "Variables", "Variables", "Vars";
    VAR_ASKED = "Se pregunta al enviar", "Es pregunta en enviar", "Asked for when sending";
    VAR_GENERATED = "Se genera un valor nuevo en cada envío", "Es genera un valor nou a cada enviament", "A new value is made up each time it is sent";
    VAR_PROCESS = "Del archivo .env de la colección o del sistema", "Del fitxer .env de la col·lecció o del sistema", "From the collection's .env file or the system";
    VAR_UNKNOWN = "Esta variable no existe aquí", "Aquesta variable no existeix aquí", "This variable does not exist here";
    VERIFY_TLS = "Comprobar los certificados TLS", "Comprova els certificats TLS", "Check TLS certificates";
    VERSION = "Versión", "Versió", "Version";
    VERSION_HELP = "Versión instalada: clic para buscar actualizaciones", "Versió instal·lada: clic per cercar actualitzacions", "Installed version: click to check for updates";
    WEBSITE = "Web", "Web", "Website";
    WRAP_LINES = "Partir las líneas largas", "Parteix les línies llargues", "Wrap long lines";
    ZERO_NO_LIMIT = "0 = sin límite", "0 = sense límit", "0 = no limit";
    ZOOM = "Tamaño", "Mida", "Size";
}

#[cfg(test)]
mod tests {
    use super::{number, set_lang};
    use thunderapi_core::Lang;

    #[test]
    fn thousands() {
        set_lang(Lang::Es);
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(1_000), "1.000");
        assert_eq!(number(1_234_567), "1.234.567");
    }
}
