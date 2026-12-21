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

/// Quantity with its name: `1 key`, `2,000 keys`.
pub fn count(value: usize, one: Text, many: Text) -> String {
    format!(
        "{} {}",
        number(value),
        tr(if value == 1 { one } else { many })
    )
}

macro_rules! texts {
    ($($name:ident = $es:literal, $ca:literal, $en:literal;)*) => {
        $(pub const $name: Text = Text::new($es, $ca, $en);)*
    };
}

texts! {
    ABORT = "Abortar", "Avorta", "Abort";
    ABORT_BODY = "Se descartará la operación a medias y el repositorio volverá a como estaba antes de empezarla.", "Es descartarà l'operació a mitges i el repositori tornarà a com estava abans de començar-la.", "The operation halfway will be thrown away and the repository will go back to how it was before it started.";
    ABOUT = "Acerca de", "Quant a", "About";
    ABOUT_BLURB = "Cliente de Git nativo, rápido y que no se congela.", "Client de Git natiu, ràpid i que no es congela.", "A fast native Git client that never freezes.";
    ADD = "Añadir", "Afegeix", "Add";
    ADD_EXISTING = "Añadir existente", "Afegeix-ne un d'existent", "Add existing";
    ADD_REMOTE = "Añadir remoto", "Afegeix un remot", "Add remote";
    ADVANCED = "Avanzado", "Avançat", "Advanced";
    AFTER = "Después", "Després", "After";
    ALL_BRANCHES = "Todas las ramas", "Totes les branques", "All branches";
    ALL_OURS = "Todo nuestro", "Tot el nostre", "All ours";
    ALL_RELEASES = "Todas las versiones", "Totes les versions", "All releases";
    ALL_REMOTES = "Todos los remotos", "Tots els remots", "All remotes";
    ALL_THEIRS = "Todo suyo", "Tot el seu", "All theirs";
    ALREADY_A_REPO = "Esta carpeta ya es un repositorio", "Aquesta carpeta ja és un repositori", "This folder is already a repository";
    AMEND = "Corregir el último commit", "Esmena l'últim commit", "Amend last commit";
    AMEND_HELP = "Sustituye el último commit por uno con estos cambios y este mensaje", "Substitueix l'últim commit per un amb aquests canvis i aquest missatge", "Replaces the last commit with one that has these changes and this message";
    ANNOTATED_TAG = "Etiqueta anotada (con mensaje)", "Etiqueta anotada (amb missatge)", "Annotated tag (with a message)";
    APPEARANCE = "Aspecto", "Aspecte", "Appearance";
    APPLY_IN_PROGRESS = "Aplicando parches", "Aplicant pedaços", "Applying patches";
    APPLY_STASH = "Aplicar stash", "Aplica l'stash", "Apply stash";
    ARCHIVE = "Exportar como zip…", "Exporta com a zip…", "Export as zip…";
    AUTHOR = "Autor", "Autor", "Author";
    AUTHOR_HELP = "Autor de este commit, como «Nombre <email>»; vacío usa la identidad configurada", "Autor d'aquest commit, com «Nom <email>»; buit fa servir la identitat configurada", "Author of this commit, as \"Name <email>\"; empty uses the configured identity";
    AUTO_FETCH = "Fetch automático", "Fetch automàtic", "Automatic fetch";
    AUTO_FETCH_HELP = "minutos entre fetch de los repositorios abiertos (0 = nunca)", "minuts entre fetch dels repositoris oberts (0 = mai)", "minutes between fetches of the open repositories (0 = never)";
    BACK = "Volver", "Torna", "Back";
    BASE = "Base", "Base", "Base";
    BEFORE = "Antes", "Abans", "Before";
    BINARY_CONFLICT = "Es un archivo binario: elige nuestra versión o la suya.", "És un fitxer binari: tria la nostra versió o la seva.", "It is a binary file: choose our version or theirs.";
    BINARY_FILE = "Archivo binario", "Fitxer binari", "Binary file";
    BISECT_IN_PROGRESS = "Bisect en curso", "Bisect en curs", "Bisect in progress";
    BLAME = "Blame", "Blame", "Blame";
    BRANCH = "Rama", "Branca", "Branch";
    BRANCHES = "Ramas", "Branques", "Branches";
    BRANCHES_TO_PUSH = "Ramas que enviar", "Branques que cal enviar", "Branches to push";
    BRANCH_EXISTS = "Ya hay una rama con este nombre", "Ja hi ha una branca amb aquest nom", "There is already a branch with this name";
    BRANCH_FROM_HERE = "Nueva rama desde aquí…", "Branca nova des d'aquí…", "New branch from here…";
    BRANCH_HELP = "Crear una rama", "Crea una branca", "Create a branch";
    BRANCH_HERE = "Nueva rama aquí…", "Branca nova aquí…", "New branch here…";
    BRANCH_NAME = "Nombre de la rama", "Nom de la branca", "Branch name";
    BROWSE = "Examinar…", "Navega…", "Browse…";
    CANCEL = "Cancelar", "Cancel·la", "Cancel";
    CHANGE_MANY = "cambios", "canvis", "changes";
    CHANGE_ONE = "cambio", "canvi", "change";
    CHECKING = "Buscando…", "Cercant…", "Checking…";
    CHECKOUT = "Checkout", "Checkout", "Checkout";
    CHECKOUT_COMMIT = "Checkout de este commit…", "Checkout d'aquest commit…", "Checkout this commit…";
    CHECKOUT_NEW_BRANCH = "Cambiar a la rama nueva", "Canvia a la branca nova", "Switch to the new branch";
    CHECKOUT_REMOTE_BODY = "Crear una rama local que siga a", "Crea una branca local que segueixi", "Create a local branch that tracks";
    CHECK_FAILED = "No se ha podido comprobar", "No s'ha pogut comprovar", "Could not check";
    CHECK_NOW = "Buscar actualizaciones", "Cerca actualitzacions", "Check for updates";
    CHECK_UPDATES = "Buscar versiones nuevas al arrancar", "Cerca versions noves en arrencar", "Check for new versions on startup";
    CHERRY_PICK = "Cherry-pick", "Cherry-pick", "Cherry-pick";
    CHERRY_PICK_BODY = "Se aplicarán los cambios de este commit sobre la rama actual.", "S'aplicaran els canvis d'aquest commit sobre la branca actual.", "The changes of this commit will be applied on top of the current branch.";
    CHERRY_PICK_IN_PROGRESS = "Cherry-pick en curso", "Cherry-pick en curs", "Cherry-pick in progress";
    CHOOSE_EVERY_REGION = "Elige una versión para cada región en conflicto", "Tria una versió per a cada regió en conflicte", "Choose a version for every region in conflict";
    CLEAR_SELECTION = "Quitar la selección", "Treu la selecció", "Clear selection";
    CLICK_AGAIN = "Pulsa otra vez para confirmar", "Prem un altre cop per confirmar", "Click again to confirm";
    CLICK_TO_SELECT_LINES = "Clic para elegir líneas; Mayús+clic para un rango; arrastra para seleccionar texto", "Clic per triar línies; Maj+clic per a un interval; arrossega per seleccionar text", "Click to pick lines; Shift+click for a range; drag to select text";
    CLONE = "Clonar", "Clona", "Clone";
    CLONE_FAILED = "No se ha podido clonar", "No s'ha pogut clonar", "The clone failed";
    CLONE_FOLDER = "Carpeta para clonar", "Carpeta per clonar", "Folder for clones";
    CLONE_REPO = "Clonar un repositorio", "Clona un repositori", "Clone a repository";
    CLOSE = "Cerrar", "Tanca", "Close";
    CLOSE_BUSY_BODY = "Hay una operación en marcha en este repositorio. Si cierras la pestaña, se cancelará.", "Hi ha una operació en marxa en aquest repositori. Si tanques la pestanya, es cancel·larà.", "An operation is running in this repository. Closing the tab cancels it.";
    CLOSE_TAB = "Cerrar la pestaña", "Tanca la pestanya", "Close the tab";
    COMMIT = "Commit", "Commit", "Commit";
    COMMITTED_BY = "Commit de", "Commit de", "Committed by";
    COMMIT_HASH = "Commit", "Commit", "Commit";
    COMMIT_HELP = "Ver los cambios y hacer commit", "Mostra els canvis i fes commit", "See the changes and commit";
    COMMIT_MANY = "commits", "commits", "commits";
    COMMIT_MESSAGE = "Mensaje del commit", "Missatge del commit", "Commit message";
    COMMIT_ONE = "commit", "commit", "commit";
    COMMON_LINE = "línea común", "línia comuna", "common line";
    COMMON_LINES = "líneas comunes", "línies comunes", "common lines";
    COMPARE_WORKING_COPY = "Comparar con la copia de trabajo", "Compara amb la còpia de treball", "Compare with the working copy";
    COMPARING = "Comparando con", "Comparant amb", "Comparing with";
    CONFIG_FILE = "Archivo de configuración", "Fitxer de configuració", "Config file";
    CONFIG_HELP = "El .git/config de este repositorio, tal cual. Se guarda entero al pulsar Guardar.", "El .git/config d'aquest repositori, tal qual. Es desa sencer en prémer Desa.", "This repository's .git/config, as is. It is saved whole when you press Save.";
    CONFLICT = "En conflicto", "En conflicte", "In conflict";
    CONFLICTED_FILES = "Hay archivos en conflicto", "Hi ha fitxers en conflicte", "There are files in conflict";
    CONTEXT_LINES = "Líneas de contexto", "Línies de context", "Context lines";
    CONTINUE = "Continuar", "Continua", "Continue";
    COPY = "Copiar", "Copia", "Copy";
    COPY_LINE = "Copiar la línea", "Copia la línia", "Copy line";
    COPY_LINES = "Copiar las líneas elegidas", "Copia les línies triades", "Copy the chosen lines";
    COPY_ERROR = "Copiar el error", "Copia l'error", "Copy error";
    COPY_FULL_PATH = "Copiar la ruta completa", "Copia el camí complet", "Copy full path";
    COPY_HASH = "Copiar el hash", "Copia el hash", "Copy hash";
    COPY_MESSAGE = "Copiar el mensaje", "Copia el missatge", "Copy message";
    COPY_NAME = "Copiar el nombre", "Copia el nom", "Copy name";
    COPY_PATH = "Copiar la ruta", "Copia el camí", "Copy path";
    COPY_URL = "Copiar la URL", "Copia l'URL", "Copy URL";
    CREATE = "Crear", "Crea", "Create";
    CREATE_BRANCH = "Crear la rama", "Crea la branca", "Create branch";
    CREATE_REPO = "Crear repositorio", "Crea un repositori", "Create repository";
    CREATE_TAG = "Crear la etiqueta", "Crea l'etiqueta", "Create tag";
    CURRENT_BRANCH = "Rama actual", "Branca actual", "Current branch";
    DATE = "Fecha", "Data", "Date";
    DATE_ORDER = "Por fecha", "Per data", "By date";
    DEFAULT_BRANCH = "la predeterminada", "la predeterminada", "the default one";
    DELETE = "Borrar", "Esborra", "Delete";
    DELETE_AFTER_APPLY = "Borrar el stash después de aplicarlo", "Esborra l'stash després d'aplicar-lo", "Delete the stash after applying it";
    DELETE_BRANCH = "Borrar la rama", "Esborra la branca", "Delete branch";
    DELETE_BRANCH_BODY = "Se borrará la rama local. Sus commits siguen en las ramas que los contengan.", "S'esborrarà la branca local. Els seus commits continuen a les branques que els continguin.", "The local branch will be deleted. Its commits stay in the branches that contain them.";
    DELETE_FORCE = "Borrar aunque no esté fusionada", "Esborra encara que no estigui fusionada", "Delete even if not merged";
    DELETE_FORCE_BODY = "La rama tiene commits que no están en ninguna otra: se perderán si no los tienes en otro sitio.", "La branca té commits que no són a cap altra: es perdran si no els tens en un altre lloc.", "The branch has commits that are in no other: they will be lost unless you have them elsewhere.";
    DELETE_REMOTE_BRANCH = "Borrar la rama en el remoto", "Esborra la branca al remot", "Delete branch on the remote";
    DELETE_REMOTE_BRANCH_BODY = "Se borrará la rama en el servidor para todos los que trabajan con él.", "S'esborrarà la branca al servidor per a tothom qui hi treballa.", "The branch will be deleted on the server for everyone who works with it.";
    DELETE_TAG = "Borrar la etiqueta", "Esborra l'etiqueta", "Delete tag";
    DELETE_TAG_BODY = "Se borrará la etiqueta local.", "S'esborrarà l'etiqueta local.", "The local tag will be deleted.";
    DELETE_TAG_REMOTE = "Borrar la etiqueta en el remoto", "Esborra l'etiqueta al remot", "Delete tag on the remote";
    DELETE_TAG_REMOTE_BODY = "Se borrará la etiqueta en el servidor para todos.", "S'esborrarà l'etiqueta al servidor per a tothom.", "The tag will be deleted on the server for everyone.";
    DEPTH = "Profundidad", "Profunditat", "Depth";
    DEPTH_HELP = "0 = historia completa", "0 = història completa", "0 = whole history";
    DESCRIPTION = "Descripción", "Descripció", "Description";
    DESTINATION = "Carpeta de destino", "Carpeta de destinació", "Destination folder";
    DESTINATION_NOT_EMPTY = "La carpeta de destino ya existe y no está vacía", "La carpeta de destinació ja existeix i no és buida", "The destination folder exists and is not empty";
    DETACHED_BODY = "Quedarás en un HEAD separado: los commits que hagas no estarán en ninguna rama hasta que crees una.", "Quedaràs en un HEAD separat: els commits que facis no seran a cap branca fins que en creïs una.", "You will be on a detached HEAD: commits you make will be on no branch until you create one.";
    DIFF_OPTIONS = "Opciones del diff", "Opcions del diff", "Diff options";
    DIFF_TOOL = "Herramienta de diff", "Eina de diff", "Diff tool";
    DIFF_TRUNCATED = "Diff muy grande: se muestra solo el principio", "Diff molt gran: només se'n mostra el principi", "Very large diff: only the start is shown";
    DISCARD = "Descartar", "Descarta", "Discard";
    DISCARD_BODY = "Los cambios de los archivos elegidos se perderán. Los archivos sin seguimiento se borrarán.", "Els canvis dels fitxers triats es perdran. Els fitxers sense seguiment s'esborraran.", "The changes of the chosen files will be lost. Untracked files will be deleted.";
    DISCARD_FILE_BODY = "Se perderán los cambios de este archivo.", "Es perdran els canvis d'aquest fitxer.", "The changes of this file will be lost.";
    DISCARD_HELP = "Descartar cambios de la copia de trabajo", "Descarta canvis de la còpia de treball", "Discard changes in the working copy";
    DISCARD_HUNK = "Descartar el bloque", "Descarta el bloc", "Discard hunk";
    DISCARD_LINES = "Descartar las líneas", "Descarta les línies", "Discard lines";
    DISCARD_LINES_BODY = "Se perderán los cambios de las líneas elegidas.", "Es perdran els canvis de les línies triades.", "The changes of the chosen lines will be lost.";
    DISCARD_UNTRACKED_BODY = "Este archivo no está en git: se borrará del disco.", "Aquest fitxer no és a git: s'esborrarà del disc.", "This file is not in git: it will be deleted from disk.";
    DOWNLOADING = "Descargando…", "Descarregant…", "Downloading…";
    DOWNLOAD_GIT = "Descargar Git", "Baixa Git", "Download Git";
    DRAG_TO_REORDER = "Arrastra para cambiar el orden", "Arrossega per canviar l'ordre", "Drag to reorder";
    DROP_STASH = "Borrar el stash", "Esborra l'stash", "Delete stash";
    DROP_STASH_BODY = "Se borrará este stash y sus cambios.", "S'esborrarà aquest stash i els seus canvis.", "This stash and its changes will be deleted.";
    DUPLICATE = "Duplicar", "Duplica", "Duplicate";
    EDITOR = "Editor", "Editor", "Editor";
    EDITOR_FAILED = "No se ha podido abrir el editor", "No s'ha pogut obrir l'editor", "The editor could not be opened";
    EDITOR_HINT = "vacío = el programa del sistema (p. ej. code -g)", "buit = el programa del sistema (p. ex. code -g)", "empty = the system's program (e.g. code -g)";
    EDIT_MESSAGE = "Mensaje…", "Missatge…", "Message…";
    EDIT_REMOTE = "Editar remoto", "Edita el remot", "Edit remote";
    EDIT_RESULT = "Editar el resultado a mano", "Edita el resultat a mà", "Edit the result by hand";
    EXCLUDE_LOCALLY = "Ignorar solo en este equipo", "Ignora només en aquest equip", "Ignore on this machine only";
    EXCLUDE_LOCALLY_HELP = "Lo añade a .git/info/exclude, que no se comparte", "L'afegeix a .git/info/exclude, que no es comparteix", "Adds it to .git/info/exclude, which is not shared";
    EXPLORER = "Explorador", "Explorador", "Explorer";
    EXPLORER_FAILED = "No se ha podido abrir el explorador", "No s'ha pogut obrir l'explorador", "The file explorer could not be opened";
    EXPLORER_HELP = "Abrir la carpeta en el explorador", "Obre la carpeta a l'explorador", "Open the folder in the file explorer";
    EXTERNAL_DIFF = "Abrir en la herramienta de diff", "Obre a l'eina de diff", "Open in the diff tool";
    FETCH = "Fetch", "Fetch", "Fetch";
    FETCH_FROM = "Fetch de", "Fetch de", "Fetch from";
    FETCH_HELP = "Traer las novedades de los remotos sin tocar tus ramas", "Porta les novetats dels remots sense tocar les teves branques", "Get what is new on the remotes without touching your branches";
    FILES = "Archivos", "Fitxers", "Files";
    FILE_HISTORY = "Historial del archivo", "Historial del fitxer", "File history";
    FILE_IN_CONFLICT = "Este archivo tiene conflictos", "Aquest fitxer té conflictes", "This file has conflicts";
    FILE_MANY = "archivos", "fitxers", "files";
    FILE_ONE = "archivo", "fitxer", "file";
    FILE_STATUS = "Estado", "Estat", "File status";
    FILTER_COMMITS = "Filtrar por mensaje, autor o hash", "Filtra per missatge, autor o hash", "Filter by message, author or hash";
    FLAT_LIST = "Lista", "Llista", "List";
    FLOW_FINISH = "Terminar", "Acaba", "Finish";
    FLOW_INIT = "Inicializar git-flow", "Inicialitza git-flow", "Initialize git-flow";
    FLOW_START = "Empezar", "Comença", "Start";
    FOLDER = "Carpeta", "Carpeta", "Folder";
    FORCE_BODY = "El remoto se sobrescribirá con tu versión. Si alguien ha enviado algo que no tienes, el push se rechaza (lease), pero los commits que reescribas desaparecerán del remoto.", "El remot se sobreescriurà amb la teva versió. Si algú ha enviat alguna cosa que no tens, el push es rebutja (lease), però els commits que reescriguis desapareixeran del remot.", "The remote will be overwritten with your version. If someone pushed something you don't have, the push is refused (lease), but commits you rewrote will disappear from the remote.";
    FORCE_PUSH = "Forzar el push", "Força el push", "Force push";
    FORCE_WARNING = "Reescribe la historia del remoto: úsalo solo si sabes por qué.", "Reescriu la història del remot: fes-lo servir només si saps per què.", "Rewrites the remote's history: use it only if you know why.";
    FORCE_WITH_LEASE = "Forzar (con lease)", "Força (amb lease)", "Force (with lease)";
    GALLERY = "Galería", "Galeria", "Gallery";
    GENERAL = "General", "General", "General";
    GIT = "Git", "Git", "Git";
    GIT_ASKS = "Git pide un dato", "Git demana una dada", "Git asks for something";
    GIT_EXECUTABLE = "Ejecutable de git", "Executable de git", "Git executable";
    GIT_FAILED = "Ha fallado", "Ha fallat", "Failed";
    GIT_FLOW = "Git-flow", "Git-flow", "Git-flow";
    GIT_FROM_PATH = "vacío = el git del PATH", "buit = el git del PATH", "empty = git from the PATH";
    GIT_MISSING = "No se encuentra git", "No es troba git", "Git was not found";
    GLOBAL_IDENTITY = "Identidad global", "Identitat global", "Global identity";
    GLOBAL_VALUE = "vacío = el valor global", "buit = el valor global", "empty = the global value";
    GONE = "desaparecida", "desapareguda", "gone";
    GO_TO_PARENT = "Ir al commit padre", "Ves al commit pare", "Go to the parent commit";
    GRAPH = "Grafo", "Graf", "Graph";
    HISTORY = "Historial", "Historial", "History";
    IDENTITY = "Identidad", "Identitat", "Identity";
    IDENTITY_HELP = "Nombre y email de los commits en este repositorio. Vacíos, se usa la identidad global.", "Nom i email dels commits en aquest repositori. Buits, es fa servir la identitat global.", "Name and email for commits in this repository. Empty, the global identity is used.";
    IGNORE = "Ignorar", "Ignora", "Ignore";
    IGNORE_WHITESPACE = "Ignorar espacios", "Ignora els espais", "Ignore whitespace";
    IMAGE_TOO_BIG = "La imagen es demasiado grande para mostrarla", "La imatge és massa gran per mostrar-la", "The image is too large to show";
    INCLUDE_UNTRACKED = "Incluir archivos sin seguimiento", "Inclou fitxers sense seguiment", "Include untracked files";
    INDEX_LOCKED = "El índice está bloqueado (.git/index.lock). Si no hay otro git en marcha, se puede borrar.", "L'índex està bloquejat (.git/index.lock). Si no hi ha cap altre git en marxa, es pot esborrar.", "The index is locked (.git/index.lock). If no other git is running, it can be removed.";
    INITIAL_BRANCH = "Rama inicial", "Branca inicial", "Initial branch";
    INTERACTIVE_HELP = "Arrastra los commits para cambiar el orden y elige qué hacer con cada uno. El primero se aplica primero.", "Arrossega els commits per canviar l'ordre i tria què fer amb cadascun. El primer s'aplica primer.", "Drag the commits to reorder them and choose what to do with each. The first one is applied first.";
    INTERACTIVE_REBASE = "Rebase interactivo", "Rebase interactiu", "Interactive rebase";
    INTERACTIVE_REBASE_FROM = "Rebase interactivo desde aquí…", "Rebase interactiu des d'aquí…", "Interactive rebase from here…";
    INVALID_NAME = "Nombre no válido para git", "Nom no vàlid per a git", "Not a valid name for git";
    INVALID_URL = "La URL no parece de un repositorio", "L'URL no sembla d'un repositori", "The URL doesn't look like a repository";
    KEEP_STAGED = "Mantener los cambios preparados", "Mantén els canvis preparats", "Keep staged changes";
    KEYRING_HELP = "Se guarda en el almacén de credenciales del sistema; ThunderAPI no guarda contraseñas por su cuenta.", "Es desa al magatzem de credencials del sistema; ThunderAPI no desa contrasenyes pel seu compte.", "It is kept in the system's credential store; ThunderAPI stores no passwords of its own.";
    LANGUAGE = "Idioma", "Idioma", "Language";
    LFS_PULL = "Descargar archivos LFS", "Baixa els fitxers LFS", "Pull LFS files";
    LFS_TRACK = "Seguir con LFS", "Segueix amb LFS", "Track with LFS";
    LFS_MISSING = "Git LFS no está instalado", "Git LFS no està instal·lat", "Git LFS is not installed";
    LICENSE_LINE = "Código abierto con licencia MIT o Apache 2.0", "Codi obert amb llicència MIT o Apache 2.0", "Open source under the MIT or Apache 2.0 license";
    LOCAL_BRANCH = "Rama local", "Branca local", "Local branch";
    LOCAL_IGNORE = "Ignorados locales", "Ignorats locals", "Local ignores";
    LOCAL_IGNORE_HELP = "Patrones de .git/info/exclude: se ignoran solo en este equipo.", "Patrons de .git/info/exclude: s'ignoren només en aquest equip.", "Patterns in .git/info/exclude: ignored on this machine only.";
    MARK_RESOLVED = "Marcar como resuelto", "Marca com a resolt", "Mark as resolved";
    MERGE = "Merge", "Merge", "Merge";
    MERGE_FF = "Avance rápido si se puede", "Avançament ràpid si es pot", "Fast-forward if possible";
    MERGE_FF_HELP = "Sin commit de merge cuando la rama actual no tiene nada nuevo", "Sense commit de merge quan la branca actual no té res de nou", "No merge commit when the current branch has nothing new";
    MERGE_FF_ONLY = "Solo avance rápido", "Només avançament ràpid", "Fast-forward only";
    MERGE_FF_ONLY_HELP = "Falla si hace falta un commit de merge", "Falla si cal un commit de merge", "Fails if a merge commit is needed";
    MERGE_HELP = "Fusionar otra rama con la actual", "Fusiona una altra branca amb l'actual", "Merge another branch into the current one";
    MERGE_INTO = "Merge en", "Merge a", "Merge into";
    MERGE_INTO_CURRENT = "Qué fusionar en", "Què cal fusionar a", "What to merge into";
    MERGE_IN_PROGRESS = "Merge en curso", "Merge en curs", "Merge in progress";
    MERGE_MESSAGE = "Mensaje del merge", "Missatge del merge", "Merge message";
    MERGE_NO_FF = "Crear siempre un commit de merge", "Crea sempre un commit de merge", "Always create a merge commit";
    MERGE_NO_FF_HELP = "Deja constancia del merge en la historia", "Deixa constància del merge a la història", "Keeps a record of the merge in the history";
    MERGE_SQUASH = "Squash", "Squash", "Squash";
    MERGE_SQUASH_HELP = "Prepara todos los cambios para un único commit, sin unir las historias", "Prepara tots els canvis per a un únic commit, sense unir les històries", "Stages all the changes for a single commit, without joining the histories";
    MERGE_TOOL = "Herramienta de merge", "Eina de merge", "Merge tool";
    MISSING = "No encontrado", "No trobat", "Not found";
    MODE_CHANGED = "Solo cambian los permisos del archivo", "Només canvien els permisos del fitxer", "Only the file's mode changed";
    MODIFIED = "Modificado", "Modificat", "Modified";
    MOVE_EXISTING_TAG = "Mover la etiqueta existente aquí", "Mou l'etiqueta existent aquí", "Move the existing tag here";
    MOVE_TO_FOLDER = "Mover a carpeta…", "Mou a una carpeta…", "Move to folder…";
    NAME = "Nombre", "Nom", "Name";
    NEW_BRANCH = "Nueva rama", "Branca nova", "New branch";
    NEW_TAG = "Nueva etiqueta", "Etiqueta nova", "New tag";
    NEW_VERSION = "Versión nueva", "Versió nova", "New version";
    NONE = "Ninguna", "Cap", "None";
    NOTHING_FOUND = "No se ha encontrado ningún repositorio", "No s'ha trobat cap repositori", "No repositories were found";
    NOTHING_STAGED = "Nada preparado", "Res preparat", "Nothing staged";
    NOT_ANCESTOR = "Este commit no está en la rama actual", "Aquest commit no és a la branca actual", "This commit is not on the current branch";
    NOT_A_REPO = "No es un repositorio git", "No és un repositori git", "Not a git repository";
    NOT_INITIALIZED = "Sin inicializar", "Sense inicialitzar", "Not initialized";
    NO_CHANGES = "Sin cambios", "Sense canvis", "No changes";
    NO_COMMITS = "Aún no hay commits", "Encara no hi ha commits", "No commits yet";
    NO_FILE_SELECTED = "Elige un archivo para ver sus cambios", "Tria un fitxer per veure'n els canvis", "Pick a file to see its changes";
    NO_FOLDER = "sin carpeta", "sense carpeta", "no folder";
    NO_IDENTITY = "Falta tu nombre y email de git (Ajustes › Git)", "Falta el teu nom i email de git (Configuració › Git)", "Your git name and email are missing (Settings › Git)";
    NO_RECENT_MESSAGES = "No hay mensajes recientes", "No hi ha missatges recents", "No recent messages";
    NO_REMOTES = "Este repositorio no tiene remotos", "Aquest repositori no té remots", "This repository has no remotes";
    NO_REPOSITORIES = "Aún no hay repositorios", "Encara no hi ha repositoris", "No repositories yet";
    NO_REPOSITORIES_HINT = "Clona uno, añade uno existente o arrastra una carpeta aquí.", "Clona'n un, afegeix-ne un d'existent o arrossega una carpeta aquí.", "Clone one, add an existing one or drop a folder here.";
    NO_RESULTS = "Sin resultados", "Sense resultats", "No results";
    OK = "Aceptar", "D'acord", "OK";
    ONTO = "sobre", "sobre", "onto";
    ONTO_THIS = "sobre este commit", "sobre aquest commit", "onto this commit";
    OPEN = "Abrir", "Obre", "Open";
    OPEN_CONFLICT_EDITOR = "Abrir el editor de conflictos", "Obre l'editor de conflictes", "Open the conflict editor";
    OPEN_FILE = "Abrir el archivo", "Obre el fitxer", "Open file";
    OPEN_WITH = "Abrir con…", "Obre amb…", "Open with…";
    OPEN_GITHUB = "ThunderAPI en GitHub", "ThunderAPI a GitHub", "ThunderAPI on GitHub";
    OPEN_SUBMODULE = "Abrir el submódulo", "Obre el submòdul", "Open submodule";
    OPERATION_RUNNING = "Operación en marcha", "Operació en marxa", "Operation running";
    OPTIONAL = "opcional", "opcional", "optional";
    OURS = "Nuestro", "Nostre", "Ours";
    OURS_THEN_THEIRS = "Nuestro y luego suyo", "Nostre i després seu", "Ours, then theirs";
    PATTERN = "Patrón", "Patró", "Pattern";
    PERF = "Rendimiento", "Rendiment", "Performance";
    PERF_CONTINUOUS = "Redibujar sin parar", "Redibuixa sense parar", "Redraw continuously";
    POP_STASH = "Aplicar y borrar", "Aplica i esborra", "Pop";
    PRUNE = "Limpiar ramas remotas borradas", "Neteja branques remotes esborrades", "Prune deleted remote branches";
    PRUNE_HELP = "Quita las ramas remotas que ya no existen en el servidor", "Treu les branques remotes que ja no existeixen al servidor", "Removes remote branches that no longer exist on the server";
    PULL = "Pull", "Pull", "Pull";
    PULL_FROM = "Pull de", "Pull de", "Pull from";
    PULL_HELP = "Traer y fusionar los cambios del remoto", "Porta i fusiona els canvis del remot", "Fetch and merge the remote's changes";
    PULL_REBASE = "Rebase en lugar de merge", "Rebase en lloc de merge", "Rebase instead of merge";
    PUSH = "Push", "Push", "Push";
    PUSH_ALL_TAGS = "Enviar todas las etiquetas", "Envia totes les etiquetes", "Push all tags";
    PUSH_BRANCH = "Push…", "Push…", "Push…";
    PUSH_HELP = "Enviar tus commits al remoto", "Envia els teus commits al remot", "Send your commits to the remote";
    PUSH_IMMEDIATELY = "Hacer push después", "Fes push després", "Push afterwards";
    PUSH_TAG = "Enviar al remoto", "Envia al remot", "Push to the remote";
    PUSH_TO = "Enviar a", "Envia a", "Push to";
    QUIT = "Salir", "Surt", "Quit";
    QUIT_BUSY_BODY = "Hay operaciones de git en marcha. Si sales, se cancelarán.", "Hi ha operacions de git en marxa. Si surts, es cancel·laran.", "Git operations are running. Quitting cancels them.";
    REBASE = "Rebase", "Rebase", "Rebase";
    REBASE_BODY = "Se reescribirán los commits de la rama para ponerlos encima:", "Es reescriuran els commits de la branca per posar-los a sobre:", "The branch's commits will be rewritten to sit on top:";
    REBASE_IN_PROGRESS = "Rebase en curso", "Rebase en curs", "Rebase in progress";
    RECENT_MESSAGES = "Mensajes recientes", "Missatges recents", "Recent messages";
    RECURSIVE_SUBMODULES = "Clonar también los submódulos", "Clona també els submòduls", "Clone submodules too";
    REFRESH = "Refrescar", "Refresca", "Refresh";
    REGION = "Región", "Regió", "Region";
    REGIONS_RESOLVED = "regiones resueltas", "regions resoltes", "regions resolved";
    RELOAD = "Recargar", "Torna a carregar", "Reload";
    REMEMBER_IN_KEYRING = "Recordar en el almacén del sistema", "Recorda-ho al magatzem del sistema", "Remember in the system keyring";
    REMOTE = "Remoto", "Remot", "Remote";
    REMOTES = "Remotos", "Remots", "Remotes";
    REMOTE_BRANCH = "Rama remota", "Branca remota", "Remote branch";
    REMOTE_EXISTS = "Ya hay un remoto con este nombre", "Ja hi ha un remot amb aquest nom", "There is already a remote with this name";
    REMOVE = "Quitar", "Treu", "Remove";
    REMOVE_FROM_LIST = "Quitar de la lista", "Treu de la llista", "Remove from the list";
    REMOVE_FROM_LIST_BODY = "Se quitará de la lista de ThunderAPI. La carpeta no se toca.", "Es traurà de la llista de ThunderAPI. La carpeta no es toca.", "It will be removed from ThunderAPI's list. The folder is not touched.";
    REMOVE_LOCK = "Borrar el bloqueo", "Esborra el bloqueig", "Remove the lock";
    REMOVE_LOCK_BODY = "Borra .git/index.lock. Hazlo solo si no hay otro programa usando git en este repositorio.", "Esborra .git/index.lock. Fes-ho només si no hi ha cap altre programa fent servir git en aquest repositori.", "Deletes .git/index.lock. Do it only if no other program is using git in this repository.";
    REMOVE_REMOTE = "Quitar el remoto", "Treu el remot", "Remove remote";
    REMOVE_REMOTE_BODY = "Se quitará el remoto y sus ramas remotas de este repositorio. El servidor no se toca.", "Es traurà el remot i les seves branques remotes d'aquest repositori. El servidor no es toca.", "The remote and its remote branches will be removed from this repository. The server is not touched.";
    RENAME = "Renombrar", "Canvia el nom", "Rename";
    RENAME_HINT = "Es el nombre de la lista y de la pestaña; la carpeta no cambia. Vacío, el de la carpeta.", "És el nom de la llista i de la pestanya; la carpeta no canvia. Buit, el de la carpeta.", "It is the name in the list and in the tab; the folder does not change. Empty, the folder's.";
    REPORT_ISSUE = "Informar de un problema", "Informa d'un problema", "Report a problem";
    REPOSITORIES = "Repositorios", "Repositoris", "Repositories";
    OPEN_ANOTHER_REPO = "Abrir otro repositorio", "Obrir un altre repositori", "Open another repository";
    REPO_SETTINGS = "Ajustes del repositorio", "Configuració del repositori", "Repository settings";
    REPO_SETTINGS_HELP = "Remotos, identidad, ignorados y configuración de este repositorio", "Remots, identitat, ignorats i configuració d'aquest repositori", "Remotes, identity, ignores and config of this repository";
    RESET = "Reset", "Reset", "Reset";
    RESET_BODY = "Mover", "Mou", "Move";
    RESET_HARD = "Reset hard", "Reset hard", "Hard reset";
    RESET_HARD_HELP = "Descarta todos los cambios: índice y copia de trabajo quedan como el commit", "Descarta tots els canvis: l'índex i la còpia de treball queden com el commit", "Throws away every change: index and working copy end up as the commit";
    RESET_HARD_WARNING = "Se perderán todos los cambios sin commit y los commits que queden fuera de cualquier rama.", "Es perdran tots els canvis sense commit i els commits que quedin fora de qualsevol branca.", "All uncommitted changes, and commits left out of every branch, will be lost.";
    RESET_MIXED = "Mixed", "Mixed", "Mixed";
    RESET_MIXED_HELP = "Conserva los cambios en la copia de trabajo, sin preparar", "Conserva els canvis a la còpia de treball, sense preparar", "Keeps the changes in the working copy, unstaged";
    RESET_SOFT = "Soft", "Soft", "Soft";
    RESET_SOFT_HELP = "Conserva los cambios preparados para un nuevo commit", "Conserva els canvis preparats per a un nou commit", "Keeps the changes staged for a new commit";
    RESET_TO_HERE = "Reset de la rama a este commit", "Reset de la branca a aquest commit", "Reset the branch to this commit";
    RESOLVE = "Resolver", "Resol", "Resolve";
    RESOLVE_CONFLICT = "Resolver el conflicto", "Resol el conflicte", "Resolve conflict";
    RESOLVE_FIRST = "Resuelve antes los conflictos", "Resol abans els conflictes", "Resolve the conflicts first";
    RESOLVE_OURS = "Resolver con lo nuestro", "Resol amb el nostre", "Resolve using ours";
    RESOLVE_THEIRS = "Resolver con lo suyo", "Resol amb el seu", "Resolve using theirs";
    RESULT = "Resultado", "Resultat", "Result";
    REVERT_BODY = "Se creará un commit que deshace los cambios de este.", "Es crearà un commit que desfà els canvis d'aquest.", "A commit that undoes this one's changes will be created.";
    REVERT_COMMIT = "Revertir el commit", "Reverteix el commit", "Revert commit";
    REVERT_IN_PROGRESS = "Revert en curso", "Revert en curs", "Revert in progress";
    SAVE = "Guardar", "Desa", "Save";
    SAVE_AND_RESOLVE = "Guardar y marcar resuelto", "Desa i marca com a resolt", "Save and mark resolved";
    SAVE_PATCH = "Guardar como parche…", "Desa com a pedaç…", "Save as patch…";
    SCAN_FOLDER = "Buscar en carpeta", "Cerca en una carpeta", "Scan folder";
    SCAN_HELP = "Busca repositorios dentro de una carpeta y los añade", "Cerca repositoris dins d'una carpeta i els afegeix", "Finds repositories inside a folder and adds them";
    SEARCH = "Buscar", "Cerca", "Search";
    SEARCH_AUTHOR = "Autor", "Autor", "Author";
    SEARCH_CONTENT = "Contenido", "Contingut", "Content";
    SEARCH_CONTENT_HELP = "Commits que añaden o quitan este texto (git log -S / -G)", "Commits que afegeixen o treuen aquest text (git log -S / -G)", "Commits that add or remove this text (git log -S / -G)";
    SEARCH_EMPTY = "Escribe algo y pulsa Intro para buscar en la historia", "Escriu alguna cosa i prem Retorn per cercar a la història", "Type something and press Enter to search the history";
    SEARCH_HASH = "Hash", "Hash", "Hash";
    SEARCH_HINT = "Buscar en la historia…", "Cerca a la història…", "Search the history…";
    SEARCH_MESSAGE = "Mensaje", "Missatge", "Message";
    SEARCH_PATH = "Ruta", "Camí", "Path";
    SEARCH_REGEX = "Expresión regular", "Expressió regular", "Regular expression";
    SEARCH_REGEX_HELP = "Interpreta el texto como expresión regular", "Interpreta el text com a expressió regular", "Treats the text as a regular expression";
    SEARCH_REPOSITORIES = "Buscar repositorios", "Cerca repositoris", "Search repositories";
    SELECT_ALL = "Todos", "Tots", "All";
    SELECT_A_COMMIT = "Elige un commit para ver sus detalles", "Tria un commit per veure'n els detalls", "Pick a commit to see its details";
    SELECT_NONE = "Ninguno", "Cap", "None";
    SETTINGS = "Ajustes", "Configuració", "Settings";
    SET_UPSTREAM = "Rama remota a seguir…", "Branca remota a seguir…", "Track remote branch…";
    SHALLOW = "clon superficial", "clon superficial", "shallow clone";
    SHORTCUTS = "Atajos de teclado", "Dreceres de teclat", "Keyboard shortcuts";
    SHORTCUT_ADD = "Añadir un repositorio existente", "Afegeix un repositori existent", "Add an existing repository";
    SHORTCUT_BRANCH = "Nueva rama", "Branca nova", "New branch";
    SHORTCUT_CLONE = "Clonar un repositorio", "Clona un repositori", "Clone a repository";
    SHORTCUT_CLOSE_TAB = "Cerrar la pestaña", "Tanca la pestanya", "Close the tab";
    SHORTCUT_COMMIT = "Hacer commit", "Fes commit", "Commit";
    SHORTCUT_COMMIT_VIEW = "Ir al estado para hacer commit", "Ves a l'estat per fer commit", "Go to the status to commit";
    SHORTCUT_FETCH = "Fetch", "Fetch", "Fetch";
    SHORTCUT_HELP = "Esta lista", "Aquesta llista", "This list";
    SHORTCUT_HOME = "Lista de repositorios", "Llista de repositoris", "Repository list";
    SHORTCUT_PERF = "Medidor de rendimiento", "Mesurador de rendiment", "Performance meter";
    SHORTCUT_PULL = "Pull", "Pull", "Pull";
    SHORTCUT_PUSH = "Push", "Push", "Push";
    SHORTCUT_REFRESH = "Volver a leer el repositorio", "Torna a llegir el repositori", "Read the repository again";
    SHORTCUT_SETTINGS = "Ajustes", "Configuració", "Settings";
    SHORTCUT_STAGE = "Preparar o quitar los archivos elegidos", "Prepara o treu els fitxers triats", "Stage or unstage the chosen files";
    SHORTCUT_MULTI = "Elegir varios archivos (sueltos o un rango)", "Tria diversos fitxers (solts o un interval)", "Choose several files (one by one or a range)";
    SHORTCUT_SELECT_ALL = "Elegir todos los archivos de la lista", "Tria tots els fitxers de la llista", "Choose all the files of the list";
    SHORTCUT_OPEN_FILE = "Abrir el archivo (clic derecho: Abrir con…)", "Obre el fitxer (clic dret: Obre amb…)", "Open the file (right-click: Open with…)";
    SHORTCUT_COPY_TEXT = "Copiar el texto elegido arrastrando en el diff", "Copia el text triat arrossegant al diff", "Copy the text chosen by dragging in the diff";
    SHORTCUT_STASH = "Stash", "Stash", "Stash";
    SHORTCUT_TABS = "Pestaña siguiente o anterior", "Pestanya següent o anterior", "Next or previous tab";
    SHORTCUT_VIEWS = "Estado, historia o búsqueda", "Estat, història o cerca", "Status, history or search";
    SHOW_BASE = "Mostrar la base", "Mostra la base", "Show base";
    SHOW_CHANGES = "Ver los cambios", "Mostra els canvis", "Show changes";
    SHOW_IN_EXPLORER = "Mostrar en el explorador", "Mostra a l'explorador", "Show in file explorer";
    SHOW_IN_HISTORY = "Ver en la historia", "Mostra a la història", "Show in history";
    SHOW_REMOTES = "Ramas remotas", "Branques remotes", "Remote branches";
    SIDE_BY_SIDE = "Lado a lado", "Costat a costat", "Side by side";
    SIGN_COMMIT = "Firmar", "Signa", "Sign";
    SIGN_HELP = "Firma el commit con tu clave GPG o SSH (-S)", "Signa el commit amb la teva clau GPG o SSH (-S)", "Signs the commit with your GPG or SSH key (-S)";
    SKIP = "Saltar", "Salta", "Skip";
    SOURCE_URL = "URL del repositorio", "URL del repositori", "Repository URL";
    STAGE = "Preparar", "Prepara", "Stage";
    STAGED_FILES = "Preparados para el commit", "Preparats per al commit", "Staged files";
    STAGE_ALL = "Preparar todo", "Prepara-ho tot", "Stage all";
    STAGE_HUNK = "Preparar el bloque", "Prepara el bloc", "Stage hunk";
    STAGE_LINES = "Preparar las líneas", "Prepara les línies", "Stage lines";
    STAGE_TO_COMMIT = "Prepara algún cambio para hacer commit", "Prepara algun canvi per fer commit", "Stage some changes to commit";
    STARTING = "Empezando…", "Començant…", "Starting…";
    START_POINT = "Desde", "Des de", "From";
    START_REBASE = "Empezar el rebase", "Comença el rebase", "Start rebase";
    STASH = "Stash", "Stash", "Stash";
    STASHES = "Stashes", "Stashes", "Stashes";
    STASH_HELP = "Guardar los cambios aparte y dejar limpia la copia de trabajo", "Desa els canvis a part i deixa neta la còpia de treball", "Put the changes aside and leave the working copy clean";
    STASH_MESSAGE = "Mensaje", "Missatge", "Message";
    STOP_TRACKING = "Dejar de seguir", "Deixa de seguir", "Stop tracking";
    STOP_TRACKING_BODY = "El archivo se quitará de git en el próximo commit, pero se queda en el disco.", "El fitxer es traurà de git en el pròxim commit, però es queda al disc.", "The file will be removed from git in the next commit, but stays on disk.";
    STORAGE_DIED = "Se ha parado el guardado de la configuración", "S'ha aturat el desament de la configuració", "Saving the settings stopped working";
    SUBMODULES = "Submódulos", "Submòduls", "Submodules";
    SUBMODULE_SYNC = "Sincronizar URL", "Sincronitza l'URL", "Sync URL";
    SUBMODULE_UPDATE = "Actualizar", "Actualitza", "Update";
    SUMMARY_HELP = "Resumen: mejor en 50 caracteres; la primera línea no debería pasar de 72", "Resum: millor en 50 caràcters; la primera línia no hauria de passar de 72", "Summary: best within 50 characters; the first line should not go past 72";
    TAG = "Etiqueta", "Etiqueta", "Tag";
    TAGS = "Etiquetas", "Etiquetes", "Tags";
    TAG_EXISTS = "Ya hay una etiqueta con este nombre", "Ja hi ha una etiqueta amb aquest nom", "There is already a tag with this name";
    TAG_HELP = "Poner una etiqueta al commit actual", "Posa una etiqueta al commit actual", "Tag the current commit";
    TAG_HERE = "Etiqueta aquí…", "Etiqueta aquí…", "Tag here…";
    TAG_MESSAGE = "Mensaje de la etiqueta", "Missatge de l'etiqueta", "Tag message";
    TAG_NAME = "Nombre de la etiqueta", "Nom de l'etiqueta", "Tag name";
    TERMINAL = "Terminal", "Terminal", "Terminal";
    TERMINAL_FAILED = "No se ha podido abrir el terminal", "No s'ha pogut obrir el terminal", "The terminal could not be opened";
    TERMINAL_HELP = "Abrir un terminal en el repositorio", "Obre un terminal al repositori", "Open a terminal in the repository";
    TERMINAL_HINT = "vacío = Windows Terminal o cmd", "buit = Windows Terminal o cmd", "empty = Windows Terminal or cmd";
    THEIRS = "Suyo", "Seu", "Theirs";
    THEIRS_THEN_OURS = "Suyo y luego nuestro", "Seu i després nostre", "Theirs, then ours";
    THEME = "Tema", "Tema", "Theme";
    THEME_DARK = "Oscuro", "Fosc", "Dark";
    THEME_LIGHT = "Claro", "Clar", "Light";
    THEME_SYSTEM = "Según el sistema", "Segons el sistema", "System";
    TOOL_HINT = "vacío = la que tenga configurada git", "buit = la que tingui configurada git", "empty = the one git has configured";
    TOPO_ORDER = "Topológico", "Topològic", "Topological";
    TREE_VIEW = "Árbol", "Arbre", "Tree";
    UNIFIED = "Unificado", "Unificat", "Unified";
    UNSTAGE = "Quitar del commit", "Treu del commit", "Unstage";
    UNSTAGED_FILES = "Sin preparar", "Sense preparar", "Unstaged files";
    UNSTAGE_ALL = "Quitar todo", "Treu-ho tot", "Unstage all";
    UNSTAGE_HUNK = "Quitar el bloque", "Treu el bloc", "Unstage hunk";
    UNSTAGE_LINES = "Quitar las líneas", "Treu les línies", "Unstage lines";
    UPDATES = "Versiones", "Versions", "Updates";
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
    UPSTREAM_OF = "Rama remota que sigue", "Branca remota que segueix", "Remote branch tracked by";
    UP_TO_DATE = "Tienes la última versión", "Tens la darrera versió", "You have the latest version";
    USE_BASE = "Base", "Base", "Base";
    USE_OURS = "Usar lo nuestro", "Fes servir el nostre", "Use ours";
    USE_THEIRS = "Usar lo suyo", "Fes servir el seu", "Use theirs";
    VERSION = "Versión", "Versió", "Version";
    VERSION_HELP = "Versión instalada: clic para buscar actualizaciones", "Versió instal·lada: clic per cercar actualitzacions", "Installed version: click to check for updates";
    WEBSITE = "Web", "Web", "Website";
    WILL_BE_DELETED = "se borrará", "s'esborrarà", "will be deleted";
    WORKING_TREE_CLEAN = "Nada que hacer: la copia de trabajo está limpia", "Res a fer: la còpia de treball és neta", "Nothing to do: the working copy is clean";
    WORKSPACE = "Espacio de trabajo", "Espai de treball", "Workspace";
    ZOOM = "Tamaño", "Mida", "Size";
}
// Accounts, SSH keys, custom actions and the rest of what reaches outside the repository.
texts! {
    ACCOUNTS = "Cuentas", "Comptes", "Accounts";
    SSH_KEYS = "Claves SSH", "Claus SSH", "SSH keys";
    CUSTOM_ACTIONS = "Acciones", "Accions", "Actions";
    ACCOUNTS_HELP = "Conecta tus cuentas de GitHub y GitLab (también GitHub Enterprise o un GitLab propio) con un token de acceso personal. Sirve para ver y clonar tus repositorios, crear repositorios nuevos, subir claves SSH y responder a git cuando pide usuario y contraseña de ese servidor. El token se guarda en el Administrador de credenciales de Windows, nunca en un archivo.", "Connecta els teus comptes de GitHub i GitLab (també GitHub Enterprise o un GitLab propi) amb un token d'accés personal. Serveix per veure i clonar els teus repositoris, crear-ne de nous, pujar claus SSH i respondre a git quan demana usuari i contrasenya d'aquest servidor. El token es desa a l'Administrador de credencials de Windows, mai en un fitxer.", "Connect your GitHub and GitLab accounts (GitHub Enterprise or your own GitLab too) with a personal access token. It is used to list and clone your repositories, create new ones, upload SSH keys and answer git when it asks for the user and password of that server. The token is kept in the Windows Credential Manager, never in a file.";
    CHECK_ACCOUNT = "Comprobar", "Comprovar", "Check";
    CLONE_WITH = "Clonar con", "Clonar amb", "Clone with";
    ACCOUNT_OK = "Funciona. Conectado como", "Funciona. Connectat com a", "It works. Signed in as";
    NO_ACCOUNTS = "No hay ninguna cuenta.", "No hi ha cap compte.", "There are no accounts.";
    ADD_ACCOUNT = "Añadir cuenta", "Afegir compte", "Add account";
    HOST = "Servidor", "Servidor", "Server";
    HOST_HELP = "github.com y gitlab.com, o la dirección de tu servidor (con http:// delante si no usa HTTPS).", "github.com i gitlab.com, o l'adreça del teu servidor (amb http:// al davant si no fa servir HTTPS).", "github.com and gitlab.com, or your server's address (with http:// in front if it has no HTTPS).";
    ACCESS_TOKEN = "Token de acceso personal", "Token d'accés personal", "Personal access token";
    TOKEN_HELP = "Con permisos de repositorios, usuario y claves SSH.", "Amb permisos de repositoris, usuari i claus SSH.", "With repository, user and SSH key scopes.";
    CREATE_TOKEN = "Crear un token", "Crear un token", "Create a token";
    CONNECT = "Conectar", "Connectar", "Connect";
    SSH_HELP = "Las claves de tu carpeta .ssh. Puedes crear una, copiar su parte pública, subirla a GitHub o GitLab, probar la conexión y elegir cuál usa git.", "Les claus de la teva carpeta .ssh. Pots crear-ne una, copiar-ne la part pública, pujar-la a GitHub o GitLab, provar la connexió i triar quina fa servir git.", "The keys in your .ssh folder. You can create one, copy its public part, upload it to GitHub or GitLab, test the connection and choose the one git uses.";
    NO_SSH_KEYS = "No hay ninguna clave SSH.", "No hi ha cap clau SSH.", "There are no SSH keys.";
    KEY_IN_USE = "La usa git", "La fa servir git", "Used by git";
    COPY_PUBLIC_KEY = "Copiar clave pública", "Copiar clau pública", "Copy public key";
    USE_FOR_GIT = "Usar con git", "Fer servir amb git", "Use with git";
    TEST_CONNECTION = "Probar conexión", "Provar connexió", "Test connection";
    ADD_TO_ACCOUNT = "Añadir a una cuenta", "Afegir a un compte", "Add to an account";
    OPEN_KEYS_PAGE = "Copiar y abrir la página de claves de", "Copiar i obrir la pàgina de claus de", "Copy and open the keys page of";
    COPIED = "Copiada", "Copiada", "Copied";
    KEY_ADDED = "Clave añadida a", "Clau afegida a", "Key added to";
    USE_DEFAULT_KEYS = "Volver a las claves por defecto", "Tornar a les claus per defecte", "Back to the default keys";
    GENERATE_KEY = "Crear clave SSH", "Crear clau SSH", "Create SSH key";
    TEST_DEFAULT = "Probar github.com", "Provar github.com", "Test github.com";
    FILE_NAME = "Nombre del archivo", "Nom del fitxer", "File name";
    KEY_COMMENT = "Comentario (normalmente tu email)", "Comentari (normalment el teu correu)", "Comment (usually your email)";
    PASSPHRASE = "Frase de contraseña (opcional)", "Frase de contrasenya (opcional)", "Passphrase (optional)";
    PASSPHRASE_AGAIN = "Repite la frase", "Repeteix la frase", "Repeat the passphrase";
    PASSPHRASE_HELP = "Protege la clave si alguien copia el archivo. Cuando git la necesite, ThunderAPI te la pedirá y puede recordarla en el Administrador de credenciales.", "Protegeix la clau si algú copia el fitxer. Quan git la necessiti, ThunderAPI te la demanarà i la pot recordar a l'Administrador de credencials.", "It protects the key if someone copies the file. When git needs it, ThunderAPI asks you and can remember it in the Credential Manager.";
    PASSPHRASES_DIFFER = "Las frases no coinciden.", "Les frases no coincideixen.", "The passphrases don't match.";
    ACTIONS_HELP = "Programas o scripts tuyos que aparecen en el menú de los commits y de los archivos. En los argumentos puedes usar estas variables:", "Programes o scripts teus que apareixen al menú dels commits i dels fitxers. Als arguments pots fer servir aquestes variables:", "Programs or scripts of yours that show up in the menu of commits and files. Their arguments can use these variables:";
    PROGRAM = "Programa", "Programa", "Program";
    ARGUMENTS = "Argumentos", "Arguments", "Arguments";
    SHOW_OUTPUT = "Esperar y mostrar lo que escribe", "Esperar i mostrar el que escriu", "Wait and show what it writes";
    ADD_ACTION = "Añadir acción", "Afegir acció", "Add action";
    NEW_ACTION = "Acción nueva", "Acció nova", "New action";
    TERMINAL_AUTO = "Automático (Git Bash si está)", "Automàtic (Git Bash si hi és)", "Automatic (Git Bash if present)";
    TERMINAL_CUSTOM = "Otro", "Un altre", "Other";
    NO_GIT_BASH = "No se encuentra Git Bash: se usará la terminal de Windows.", "No es troba Git Bash: es farà servir el terminal de Windows.", "Git Bash was not found: the Windows terminal is used.";
    ACTION_FAILED = "La acción ha fallado", "L'acció ha fallat", "The action failed";
    ACTION_OUTPUT = "Resultado de la acción", "Resultat de l'acció", "Output of the action";
    APPLY_PATCH = "Aplicar parche…", "Aplicar pedaç…", "Apply patch…";
    PATCH_FILE = "Archivo del parche", "Fitxer del pedaç", "Patch file";
    PATCH_WORKING_TREE = "Cambiar los archivos", "Canviar els fitxers", "Change the files";
    PATCH_INDEX = "Cambiar los archivos y prepararlos", "Canviar els fitxers i preparar-los", "Change the files and stage them";
    PATCH_COMMIT = "Hacer commit de cada parche (git am)", "Fer commit de cada pedaç (git am)", "Commit each patch (git am)";
    ADD_SUBMODULE = "Añadir submódulo…", "Afegir submòdul…", "Add submodule…";
    SUBMODULE_PATH = "Carpeta dentro del repositorio", "Carpeta dins del repositori", "Folder inside the repository";
    REMOVE_SUBMODULE = "Quitar submódulo", "Treure submòdul", "Remove submodule";
    REMOVE_SUBMODULE_BODY = "Se quitará de .gitmodules y se borrará su carpeta. Los cambios quedan preparados para el commit.", "Es traurà de .gitmodules i se n'esborrarà la carpeta. Els canvis queden preparats per al commit.", "It is removed from .gitmodules and its folder is deleted. The changes are left staged for the commit.";
    CREATE_PULL_REQUEST = "Crear pull request…", "Crear pull request…", "Create pull request…";
    OPEN_IN_BROWSER = "Abrir en el navegador", "Obrir al navegador", "Open in browser";
    NO_WEB_PAGE = "Este remoto no tiene página web", "Aquest remot no té pàgina web", "This remote has no web page";
    REMOTE_REPOSITORIES = "Remotos", "Remots", "Remote";
    LOCAL_REPOSITORIES = "Locales", "Locals", "Local";
    NO_ACCOUNTS_HOME = "Añade una cuenta de GitHub o GitLab para ver aquí tus repositorios.", "Afegeix un compte de GitHub o GitLab per veure aquí els teus repositoris.", "Add a GitHub or GitLab account to see your repositories here.";
    OPEN_ACCOUNTS = "Abrir Cuentas", "Obrir Comptes", "Open Accounts";
    CREATE_REMOTE_REPO = "Crear repositorio remoto", "Crear repositori remot", "Create remote repository";
    PRIVATE = "Privado", "Privat", "Private";
    PUBLIC = "Público", "Públic", "Public";
    LOAD_FAILED = "No se ha podido leer la lista", "No s'ha pogut llegir la llista", "Could not read the list";
    COPY_CLONE_URL = "Copiar URL para clonar", "Copiar URL per clonar", "Copy clone URL";
    ACTIONS_MENU = "Acciones", "Accions", "Actions";
    REFRESHED = "Repositorio actualizado", "Repositori actualitzat", "Repository refreshed";
    OP_DONE = "Hecho", "Fet", "Done";
    PICK_BRANCH = "Elegir rama", "Tria la branca", "Pick branch";
    PICK_BRANCH_BODY = "Hay varias ramas en el commit que has elegido. ¿A cuál quieres cambiar?", "Hi ha diverses branques al commit que has triat. A quina vols canviar?", "There are several branches on the commit you picked. Which one do you want to check out?";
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
