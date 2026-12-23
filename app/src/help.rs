//! The help: what each part of ThunderAPI does, by topics that open one by one, with a search.
//! It is a section of the settings page.
//!
//! The text of a topic is written in lines: `- ` starts a list item and `` `code` `` is drawn
//! as code.

use eframe::egui::text::LayoutJob;
use eframe::egui::{
    CursorIcon, Label, Rect, RichText, Role, Sense, TextFormat, Ui, WidgetInfo, vec2,
};
use thunderapi_core::Text;
use thunderapi_core::search::fold;

use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::controls;
use crate::widgets::icons;

struct Topic {
    title: Text,
    body: Text,
}

const fn topic(title: Text, body: Text) -> Topic {
    Topic { title, body }
}

const TOPICS: &[Topic] = &[
    topic(
        Text::new("Para empezar", "Per començar", "Getting started"),
        Text::new(
            "Una colección es una carpeta con archivos YAML: cada petición es un archivo, así que puedes guardarla en Git y ver sus cambios. El formato es el de Bruno (OpenCollection).\n\
             - `Nueva colección` crea una carpeta nueva; `Abrir colección` abre una que ya existe. También puedes arrastrar la carpeta a la ventana.\n\
             - Con Ctrl+N creas una petición; escribe la URL y pulsa Ctrl+Enter para enviarla.\n\
             - Ctrl+S guarda los cambios. Un punto en la pestaña indica que hay cambios sin guardar.\n\
             - Si otro programa cambia los archivos (un `git pull`, tu editor), ThunderAPI los vuelve a leer solo.",
            "Una col·lecció és una carpeta amb fitxers YAML: cada petició és un fitxer, així que la pots desar a Git i veure'n els canvis. El format és el de Bruno (OpenCollection).\n\
             - `Col·lecció nova` crea una carpeta nova; `Obre una col·lecció` obre una que ja existeix. També pots arrossegar la carpeta a la finestra.\n\
             - Amb Ctrl+N crees una petició; escriu la URL i prem Ctrl+Enter per enviar-la.\n\
             - Ctrl+S desa els canvis. Un punt a la pestanya indica que hi ha canvis sense desar.\n\
             - Si un altre programa canvia els fitxers (un `git pull`, el teu editor), ThunderAPI els torna a llegir sol.",
            "A collection is a folder of YAML files: each request is a file, so you can keep it in Git and see its changes. The format is Bruno's (OpenCollection).\n\
             - `New collection` creates a new folder; `Open collection` opens one that exists. You can also drop the folder on the window.\n\
             - Ctrl+N creates a request; write its URL and press Ctrl+Enter to send it.\n\
             - Ctrl+S saves the changes. A dot on the tab means there are changes not saved.\n\
             - When another program changes the files (a `git pull`, your editor), ThunderAPI reads them again by itself.",
        ),
    ),
    topic(
        Text::new(
            "Lista y árbol de peticiones",
            "Llista i arbre de peticions",
            "The list and the tree of requests",
        ),
        Text::new(
            "En la pestaña Colecciones puedes agruparlas en carpetas, plegarlas y elegir varias a la vez (casilla, Ctrl+Clic o Mayús+Clic) para abrirlas, moverlas o quitarlas de la lista. Quitarlas no borra sus archivos. Arrastra una colección a otra carpeta, o una carpeta más arriba o más abajo, para ponerlas en el orden que quieras.\n\
             Dentro de una colección, a la izquierda:\n\
             - El clic derecho en una petición o carpeta tiene ejecutar, comparar, clonar, renombrar, mover, copiar como cURL y abrir en tu editor.\n\
             - El botón junto al filtro pliega o despliega todas las carpetas.\n\
             - Ctrl+K busca una petición por su nombre, carpeta o URL y la abre.",
            "A la pestanya Col·leccions les pots agrupar en carpetes, plegar-les i triar-ne diverses alhora (casella, Ctrl+Clic o Maj+Clic) per obrir-les, moure-les o treure-les de la llista. Treure-les no n'esborra els fitxers. Arrossega una col·lecció a una altra carpeta, o una carpeta més amunt o més avall, per posar-les en l'ordre que vulguis.\n\
             Dins d'una col·lecció, a l'esquerra:\n\
             - El clic dret en una petició o carpeta té executar, comparar, clonar, canviar el nom, moure, copiar com a cURL i obrir al teu editor.\n\
             - El botó del costat del filtre plega o desplega totes les carpetes.\n\
             - Ctrl+K cerca una petició pel nom, la carpeta o la URL i l'obre.",
            "In the Collections tab you can group them in folders, fold them and choose several at once (box, Ctrl+Click or Shift+Click) to open them, move them or take them off the list. That doesn't delete their files. Drag a collection to another folder, or a folder further up or down, to put them in the order you like.\n\
             Inside a collection, on the left:\n\
             - A right click on a request or folder has run, compare, clone, rename, move, copy as cURL and open in your editor.\n\
             - The button next to the filter folds or unfolds every folder.\n\
             - Ctrl+K finds a request by its name, folder or URL and opens it.",
        ),
    ),
    topic(
        Text::new(
            "Partes de una petición",
            "Parts d'una petició",
            "The parts of a request",
        ),
        Text::new(
            "- Parámetros: los de consulta (`?a=1`) van a la par con la URL; los de ruta salen de escribir `:nombre` en ella.\n\
             - Cuerpo: JSON, XML, texto, formulario, multipart con archivos, un archivo entero o GraphQL. `Formatear` ordena el JSON o el XML.\n\
             - Cabeceras: las que ponen la colección y las carpetas se heredan y salen debajo.\n\
             - Ajustes: tiempo máximo, redirecciones y si se codifica la URL.\n\
             - Docs: notas para quien use la petición.\n\
             - `Editar como texto` cambia una tabla por líneas `nombre: valor`, cómodo para pegar muchas de golpe.\n\
             - En la lista de métodos, `Otro…` permite escribir cualquiera.",
            "- Paràmetres: els de consulta (`?a=1`) van alhora amb la URL; els de ruta surten d'escriure-hi `:nom`.\n\
             - Cos: JSON, XML, text, formulari, multipart amb fitxers, un fitxer sencer o GraphQL. `Formata` ordena el JSON o l'XML.\n\
             - Capçaleres: les que posen la col·lecció i les carpetes s'hereten i surten a sota.\n\
             - Configuració: temps màxim, redireccions i si es codifica la URL.\n\
             - Docs: notes per a qui faci servir la petició.\n\
             - `Edita com a text` canvia una taula per línies `nom: valor`, còmode per enganxar-ne moltes de cop.\n\
             - A la llista de mètodes, `Un altre…` permet escriure'n qualsevol.",
            "- Params: query ones (`?a=1`) go in step with the URL; path ones come from writing `:name` in it.\n\
             - Body: JSON, XML, text, form, multipart with files, a whole file or GraphQL. The format button lays out JSON or XML.\n\
             - Headers: the ones the collection and the folders set are inherited and shown below.\n\
             - Settings: timeout, redirects and whether the URL is encoded.\n\
             - Docs: notes for whoever uses the request.\n\
             - `Edit as text` turns a table into `name: value` lines, handy to paste many at once.\n\
             - In the list of methods, `Other…` lets you write any.",
        ),
    ),
    topic(
        Text::new(
            "Variables y entornos",
            "Variables i entorns",
            "Variables and environments",
        ),
        Text::new(
            "Escribe `{{nombre}}` en cualquier campo. Al teclear `{{` salen las que existen; en verde, las que tienen valor; en rojo, las que no. Pasa el ratón para ver su valor.\n\
             Si un nombre está en varios sitios, gana el más cercano, de menos a más: globales (Ajustes), colección, entorno, carpeta, petición y las que guardan los scripts.\n\
             - Un entorno (desarrollo, producción…) es un juego de valores; se elige arriba a la derecha y puede heredar de otro.\n\
             - Marca una variable como secreta y su valor irá al almacén de credenciales del sistema, nunca al archivo.\n\
             - `{{?Pregunta}}` pide el valor cada vez que envías.\n\
             - `{{$randomUUID}}`, `{{$timestamp}}` y otras se generan solas; `{{process.env.NOMBRE}}` lee el archivo `.env` de la colección.\n\
             - Entornos › Variables en uso muestra qué valor gana y de dónde sale.",
            "Escriu `{{nom}}` a qualsevol camp. En teclejar `{{` surten les que existeixen; en verd, les que tenen valor; en vermell, les que no. Passa-hi el ratolí per veure'n el valor.\n\
             Si un nom és a diversos llocs, guanya el més proper, de menys a més: globals (Configuració), col·lecció, entorn, carpeta, petició i les que desen els scripts.\n\
             - Un entorn (desenvolupament, producció…) és un joc de valors; es tria a dalt a la dreta i pot heretar d'un altre.\n\
             - Marca una variable com a secreta i el seu valor anirà al magatzem de credencials del sistema, mai al fitxer.\n\
             - `{{?Pregunta}}` demana el valor cada vegada que envies.\n\
             - `{{$randomUUID}}`, `{{$timestamp}}` i d'altres es generen soles; `{{process.env.NOM}}` llegeix el fitxer `.env` de la col·lecció.\n\
             - Entorns › Variables en ús mostra quin valor guanya i d'on surt.",
            "Write `{{name}}` in any field. Typing `{{` lists the ones there are; green ones have a value, red ones don't. Hover one to see its value.\n\
             If a name is in several places the closest wins, from least to most: global (Settings), collection, environment, folder, request and the ones scripts keep.\n\
             - An environment (development, production…) is a set of values; it is chosen at the top right and can inherit from another.\n\
             - Mark a variable as secret and its value goes to the system's credential store, never to the file.\n\
             - `{{?Question}}` asks for the value every time you send.\n\
             - `{{$randomUUID}}`, `{{$timestamp}}` and others are made up; `{{process.env.NAME}}` reads the collection's `.env` file.\n\
             - Environments › Variables in use shows which value wins and where it comes from.",
        ),
    ),
    topic(
        Text::new("La respuesta", "La resposta", "The response"),
        Text::new(
            "Arriba están el estado, el tiempo y el tamaño. `Formateado` ordena y colorea el cuerpo; `Sin formato` lo enseña tal como llegó.\n\
             - Ctrl+F busca en el cuerpo sin distinguir mayúsculas ni tildes.\n\
             - El campo de al lado filtra el JSON con una ruta: `$.items[*].id`, `$..nombre`.\n\
             - `Guardar…` escribe el cuerpo en un archivo; las imágenes se ven y lo binario se muestra en hexadecimal.\n\
             - Cronología enseña lo que se envió de verdad, con las redirecciones.\n\
             - Los eventos (SSE) aparecen según llegan; `Parar` corta y se queda con lo recibido.",
            "A dalt hi ha l'estat, el temps i la mida. `Formatat` ordena i acoloreix el cos; `Sense format` l'ensenya tal com va arribar.\n\
             - Ctrl+F cerca al cos sense distingir majúscules ni accents.\n\
             - El camp del costat filtra el JSON amb una ruta: `$.items[*].id`, `$..nom`.\n\
             - `Desa…` escriu el cos en un fitxer; les imatges es veuen i el binari es mostra en hexadecimal.\n\
             - Cronologia ensenya el que es va enviar de debò, amb les redireccions.\n\
             - Els esdeveniments (SSE) apareixen a mesura que arriben; `Atura` talla i es queda amb el que s'ha rebut.",
            "At the top are the status, the time and the size. The formatted view lays out and colours the body; the raw one shows it as it came.\n\
             - Ctrl+F searches the body, ignoring capitals and accents.\n\
             - The field next to it filters JSON with a path: `$.items[*].id`, `$..name`.\n\
             - `Save…` writes the body to a file; images are drawn and binary content is shown in hexadecimal.\n\
             - The timeline shows what was really sent, with its redirects.\n\
             - Events (SSE) appear as they arrive; `Stop` ends it and keeps what came.",
        ),
    ),
    topic(
        Text::new("Autenticación", "Autenticació", "Authentication"),
        Text::new(
            "Se pone en la petición, en una carpeta o en la colección; lo que esté en `Heredar` usa la de arriba, así que basta con escribirla una vez.\n\
             - Hay Basic, Bearer, Digest, WSSE, API key, AWS Signature v4, OAuth 1.0 y OAuth 2.0.\n\
             - OAuth 2.0 pide el token por ti (con el navegador si hace falta) y puede renovarlo solo. Los tokens solo están en memoria.\n\
             - Los certificados de cliente (mTLS) están en Ajustes › Red.\n\
             - Guarda las contraseñas en variables secretas del entorno en vez de escribirlas en la petición.",
            "Es posa a la petició, en una carpeta o a la col·lecció; el que estigui en `Hereta` fa servir la de dalt, així que n'hi ha prou d'escriure-la una vegada.\n\
             - Hi ha Basic, Bearer, Digest, WSSE, API key, AWS Signature v4, OAuth 1.0 i OAuth 2.0.\n\
             - OAuth 2.0 demana el token per tu (amb el navegador si cal) i el pot renovar sol. Els tokens només són a la memòria.\n\
             - Els certificats de client (mTLS) són a Configuració › Xarxa.\n\
             - Desa les contrasenyes en variables secretes de l'entorn en comptes d'escriure-les a la petició.",
            "It is set in the request, in a folder or in the collection; whatever is on `Inherit` uses the one above, so it is enough to write it once.\n\
             - There are Basic, Bearer, Digest, WSSE, API key, AWS Signature v4, OAuth 1.0 and OAuth 2.0.\n\
             - OAuth 2.0 gets the token for you (with the browser if needed) and can refresh it by itself. Tokens are only in memory.\n\
             - Client certificates (mTLS) are in Settings › Network.\n\
             - Keep passwords in secret variables of the environment instead of writing them in the request.",
        ),
    ),
    topic(
        Text::new("WebSocket", "WebSocket", "WebSocket"),
        Text::new(
            "Al crear una petición, elige `WebSocket` y escribe una URL `ws://` o `wss://`.\n\
             - `Conectar` abre la conexión con sus cabeceras y autenticación; a la derecha se ve lo que va y viene.\n\
             - Guarda en la petición los mensajes que uses a menudo; con Ctrl+Enter envías el que tienes delante. Pueden llevar variables.\n\
             - En Ajustes de la petición, `Mantener viva` manda un ping cada cierto tiempo.",
            "En crear una petició, tria `WebSocket` i escriu una URL `ws://` o `wss://`.\n\
             - `Connecta` obre la connexió amb les seves capçaleres i autenticació; a la dreta es veu el que va i ve.\n\
             - Desa a la petició els missatges que facis servir sovint; amb Ctrl+Enter envies el que tens al davant. Poden portar variables.\n\
             - A Configuració de la petició, `Mantén viva` envia un ping cada cert temps.",
            "When creating a request choose `WebSocket` and write a `ws://` or `wss://` URL.\n\
             - `Connect` opens the connection with its headers and authentication; what comes and goes is on the right.\n\
             - Keep in the request the messages you use often; Ctrl+Enter sends the one in front. They can have variables.\n\
             - In the request's Settings, `Keep alive` sends a ping every so often.",
        ),
    ),
    topic(
        Text::new(
            "Aserciones, tests y scripts",
            "Assercions, tests i scripts",
            "Assertions, tests and scripts",
        ),
        Text::new(
            "Las aserciones comprueban la respuesta sin escribir código: `res.status` es igual a `200`, `res.body.items` tiene longitud `3`.\n\
             Los scripts son JavaScript con las funciones de Bruno. Se ejecutan antes de enviar o después de recibir:\n\
             - El editor sugiere mientras escribes: las funciones, tus variables y los campos de la última respuesta. Ctrl+Espacio las pide, Tab o Intro eligen.\n\
             - `Qué puedo usar` abre la lista de todo lo que hay, con su explicación y un buscador; un clic lo escribe. `Ejemplos` trae scripts hechos.\n\
             - `bru.setVar(\"token\", res.body.token)` guarda un valor para las siguientes peticiones.\n\
             - `bru.setEnvVar(\"id\", 7)` cambia una variable del entorno.\n\
             - `test(\"va bien\", () => expect(res.status).to.equal(200))` es un test.\n\
             - No pueden leer tus archivos ni abrir programas, y tienen un tiempo máximo. En Ajustes › Scripts y privacidad puedes impedir que envíen peticiones.\n\
             - El resultado y lo que escribe `console.log` salen en la pestaña Tests de la respuesta.",
            "Les assercions comproven la resposta sense escriure codi: `res.status` és igual a `200`, `res.body.items` té longitud `3`.\n\
             Els scripts són JavaScript amb les funcions de Bruno. S'executen abans d'enviar o després de rebre:\n\
             - L'editor suggereix mentre escrius: les funcions, les teves variables i els camps de l'última resposta. Ctrl+Espai els demana, Tab o Retorn trien.\n\
             - `Què puc fer servir` obre la llista de tot el que hi ha, amb la seva explicació i un cercador; un clic ho escriu. `Exemples` porta scripts fets.\n\
             - `bru.setVar(\"token\", res.body.token)` desa un valor per a les peticions següents.\n\
             - `bru.setEnvVar(\"id\", 7)` canvia una variable de l'entorn.\n\
             - `test(\"va bé\", () => expect(res.status).to.equal(200))` és un test.\n\
             - No poden llegir els teus fitxers ni obrir programes, i tenen un temps màxim. A Configuració › Scripts i privadesa pots impedir que enviïn peticions.\n\
             - El resultat i el que escriu `console.log` surten a la pestanya Tests de la resposta.",
            "Assertions check the response without writing code: `res.status` equals `200`, `res.body.items` has length `3`.\n\
             Scripts are JavaScript with Bruno's functions. They run before sending or after receiving:\n\
             - The editor suggests while you write: the functions, your variables and the fields of the last answer. Ctrl+Space asks for them, Tab or Enter choose.\n\
             - `What can I use` opens the list of everything there is, explained and with a search; a click writes it. `Examples` has scripts ready to use.\n\
             - `bru.setVar(\"token\", res.body.token)` keeps a value for the next requests.\n\
             - `bru.setEnvVar(\"id\", 7)` changes a variable of the environment.\n\
             - `test(\"works\", () => expect(res.status).to.equal(200))` is a test.\n\
             - They can't read your files or open programs, and they have a time limit. In Settings › Scripts and privacy you can stop them from sending requests.\n\
             - The result and what `console.log` writes are in the Tests tab of the response.",
        ),
    ),
    topic(
        Text::new(
            "Ejecutar una carpeta (runner)",
            "Executar una carpeta (runner)",
            "Running a folder (the runner)",
        ),
        Text::new(
            "Envía en orden todas las peticiones de una carpeta o de la colección y dice cuáles fallan. Está en el clic derecho de la carpeta.\n\
             - Una petición es correcta si hay respuesta y pasan sus aserciones y tests. Un error 500 también es una respuesta: para que cuente como fallo, comprueba `res.status`.\n\
             - Con un archivo CSV o JSON, cada fila es una vuelta y sus columnas son variables.\n\
             - Puedes repetir, hacer una pausa entre peticiones, elegir por etiquetas o parar en el primer fallo.\n\
             - Al terminar, `JUnit` y `JSON` guardan el informe, sin cabeceras ni cuerpos.",
            "Envia en ordre totes les peticions d'una carpeta o de la col·lecció i diu quines fallen. És al clic dret de la carpeta.\n\
             - Una petició és correcta si hi ha resposta i passen les seves assercions i tests. Un error 500 també és una resposta: perquè compti com a fallada, comprova `res.status`.\n\
             - Amb un fitxer CSV o JSON, cada fila és una volta i les seves columnes són variables.\n\
             - Pots repetir, fer una pausa entre peticions, triar per etiquetes o aturar-te a la primera fallada.\n\
             - En acabar, `JUnit` i `JSON` desen l'informe, sense capçaleres ni cossos.",
            "Sends in order every request of a folder or of the collection and says which ones fail. It is in the folder's right click.\n\
             - A request is right when there is a response and its assertions and tests pass. A 500 error is a response too: to count it as a failure, check `res.status`.\n\
             - With a CSV or JSON file, each row is an iteration and its columns are variables.\n\
             - You can repeat, pause between requests, choose by tag or stop at the first failure.\n\
             - When it ends, `JUnit` and `JSON` save the report, without headers or bodies.",
        ),
    ),
    topic(
        Text::new(
            "Comparar respuestas",
            "Comparar respostes",
            "Comparing responses",
        ),
        Text::new(
            "Envía la misma petición a dos entornos, o dos peticiones distintas, y enseña en qué se diferencian: estado, cabeceras y cada campo del JSON.\n\
             - `Capturar` guarda una respuesta para compararla más adelante. Se queda en tu ordenador, con las cabeceras sensibles ocultas.\n\
             - En Reglas dices qué no cuenta: rutas como `$..updatedAt`, cabeceras, el orden de las listas o una tolerancia para los números.",
            "Envia la mateixa petició a dos entorns, o dues peticions diferents, i ensenya en què es diferencien: estat, capçaleres i cada camp del JSON.\n\
             - `Captura` desa una resposta per comparar-la més endavant. Es queda al teu ordinador, amb les capçaleres sensibles amagades.\n\
             - A Regles dius què no compta: rutes com `$..updatedAt`, capçaleres, l'ordre de les llistes o una tolerància per als números.",
            "Sends the same request to two environments, or two different requests, and shows how they differ: status, headers and each field of the JSON.\n\
             - `Capture` keeps a response to compare it later. It stays on your computer, with sensitive headers hidden.\n\
             - In Rules you say what doesn't count: paths like `$..updatedAt`, headers, the order of lists or a tolerance for numbers.",
        ),
    ),
    topic(
        Text::new(
            "Importar y copiar como código",
            "Importar i copiar com a codi",
            "Importing and copying as code",
        ),
        Text::new(
            "`Importar` (Ctrl+I) lee colecciones de Postman e Insomnia, OpenAPI y Swagger, HAR, archivos `.http` y comandos cURL. Antes de crear nada enseña qué trae y qué no se puede traer. Nada de lo importado se ejecuta.\n\
             - También puedes pegar un comando cURL en la URL de una petición nueva.\n\
             - `cURL` y `Código` copian la petición lista para la terminal o para programar, en diez lenguajes.",
            "`Importa` (Ctrl+I) llegeix col·leccions de Postman i Insomnia, OpenAPI i Swagger, HAR, fitxers `.http` i ordres cURL. Abans de crear res ensenya què porta i què no es pot portar. Res del que s'importa no s'executa.\n\
             - També pots enganxar una ordre cURL a la URL d'una petició nova.\n\
             - `cURL` i `Codi` copien la petició a punt per a la terminal o per programar, en deu llenguatges.",
            "`Import` (Ctrl+I) reads Postman and Insomnia collections, OpenAPI and Swagger, HAR, `.http` files and cURL commands. Before creating anything it shows what comes over and what can't. Nothing imported is run.\n\
             - You can also paste a cURL command in the URL of a new request.\n\
             - `cURL` and `Code` copy the request ready for the terminal or to program with, in ten languages.",
        ),
    ),
    topic(
        Text::new(
            "Cookies e historial",
            "Galetes i historial",
            "Cookies and history",
        ),
        Text::new(
            "Las cookies que envían los servidores se guardan en memoria y se mandan solas, como en un navegador.\n\
             - En la pestaña Cookies de la respuesta o en Entornos › Cookies puedes verlas y borrarlas.\n\
             - El historial guarda lo que has enviado; al pulsar una entrada vuelves a ver su respuesta mientras no cierres ThunderAPI.\n\
             - Entre sesiones solo se recuerda qué se envió y cómo fue: ni cabeceras, ni cuerpos, ni lo que va tras el `?`. Se puede quitar en Ajustes › Scripts y privacidad.",
            "Les galetes que envien els servidors es desen a la memòria i s'envien soles, com en un navegador.\n\
             - A la pestanya Galetes de la resposta o a Entorns › Galetes les pots veure i esborrar.\n\
             - L'historial desa el que has enviat; en prémer una entrada en tornes a veure la resposta mentre no tanquis ThunderAPI.\n\
             - Entre sessions només es recorda què es va enviar i com va anar: ni capçaleres, ni cossos, ni el que va darrere del `?`. Es pot treure a Configuració › Scripts i privadesa.",
            "The cookies servers send are kept in memory and sent by themselves, like in a browser.\n\
             - In the Cookies tab of the response or in Environments › Cookies you can see and delete them.\n\
             - The history keeps what you have sent; click an entry to see its response again until you close ThunderAPI.\n\
             - Between sessions only what was sent and how it went is remembered: no headers, no bodies, nothing after the `?`. It can be turned off in Settings › Scripts and privacy.",
        ),
    ),
    topic(
        Text::new(
            "Red y problemas al conectar",
            "Xarxa i problemes en connectar",
            "Network and connection problems",
        ),
        Text::new(
            "- Certificado no válido: si es de tu empresa, añade su autoridad en Ajustes › Red. Desactivar la comprobación es el último recurso; la barra de abajo te lo recordará.\n\
             - Tiempo agotado: súbelo en Ajustes › Red o en los ajustes de la petición; 0 es sin límite.\n\
             - Proxy: por defecto se usa el del sistema; puedes escribir otro.\n\
             - Una variable en rojo se envía tal cual, con sus llaves: revisa qué entorno está elegido.\n\
             - Las respuestas muy grandes se cortan al llegar al máximo de Ajustes, y se avisa.",
            "- Certificat no vàlid: si és de la teva empresa, afegeix-ne l'autoritat a Configuració › Xarxa. Desactivar la comprovació és l'últim recurs; la barra de baix t'ho recordarà.\n\
             - Temps esgotat: apuja'l a Configuració › Xarxa o a la configuració de la petició; 0 és sense límit.\n\
             - Proxy: per defecte es fa servir el del sistema; en pots escriure un altre.\n\
             - Una variable en vermell s'envia tal qual, amb les seves claus: revisa quin entorn hi ha triat.\n\
             - Les respostes molt grans es tallen en arribar al màxim de Configuració, i s'avisa.",
            "- Invalid certificate: if it is your company's, add its authority in Settings › Network. Turning the check off is the last resort; the bar below will remind you.\n\
             - Timeout: raise it in Settings › Network or in the request's settings; 0 is no limit.\n\
             - Proxy: the system's is used by default; you can write another.\n\
             - A red variable is sent as it is, with its braces: check which environment is chosen.\n\
             - Very large responses are cut at the largest size in Settings, and you are told.",
        ),
    ),
];

/// With this many results or fewer, a search shows them already open.
const OPEN_RESULTS: usize = 3;

#[derive(Default)]
pub struct Help {
    query: String,
    /// The topic open.
    open: Option<usize>,
}

impl Help {
    pub fn ui(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        ui.label(RichText::new(tr(i18n::HELP_INTRO)).color(p.muted));
        ui.add_space(8.0);
        let width = ui.available_width();
        controls::search_field(ui, &mut self.query, tr(i18n::HELP_SEARCH), width);
        ui.add_space(8.0);
        let found = matching(&self.query);
        if found.is_empty() {
            ui.label(RichText::new(tr(i18n::NO_MATCHES)).color(p.muted));
        }
        let searched = !self.query.trim().is_empty() && found.len() <= OPEN_RESULTS;
        for i in found {
            let topic = &TOPICS[i];
            let open = searched || self.open == Some(i);
            controls::card(ui, |ui| {
                ui.set_width(ui.available_width());
                let color = if open { p.accent_ink } else { p.ink };
                let size = vec2(ui.available_width(), 22.0);
                let (rect, row) = ui.allocate_exact_size(size, Sense::click());
                row.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr(topic.title)));
                let galley = ui.painter().layout_no_wrap(
                    tr(topic.title).to_owned(),
                    theme::semibold(14.0),
                    color,
                );
                let at = rect.left_center() - vec2(0.0, galley.size().y / 2.0);
                ui.painter().galley(at, galley, color);
                let icon = if open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                };
                let place =
                    Rect::from_center_size(rect.right_center() - vec2(8.0, 0.0), vec2(16.0, 16.0));
                icons::paint(ui.painter(), place, icon, p.muted);
                if row.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.open = (!open).then_some(i);
                }
                if open {
                    ui.add_space(4.0);
                    body(ui, tr(topic.body));
                }
            });
            ui.add_space(6.0);
        }
    }
}

/// The topics with every word of `query`, in the language of the window.
fn matching(query: &str) -> Vec<usize> {
    let query = fold(query);
    TOPICS
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let text = fold(&format!("{} {}", tr(t.title), tr(t.body)));
            query.split_whitespace().all(|w| text.contains(w))
        })
        .map(|(i, _)| i)
        .collect()
}

fn body(ui: &mut Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 5.0;
    for line in text.split('\n') {
        match line.strip_prefix("- ") {
            Some(item) => {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(palette(ui).muted));
                    paragraph(ui, item);
                });
            }
            None => paragraph(ui, line),
        }
    }
}

fn paragraph(ui: &mut Ui, line: &str) {
    let p = palette(ui);
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for (i, piece) in line.split('`').enumerate() {
        let format = if i % 2 == 1 {
            TextFormat {
                background: p.hover,
                ..TextFormat::simple(theme::mono(), p.ink)
            }
        } else {
            TextFormat::simple(theme::body(), p.ink)
        };
        job.append(piece, 0.0, format);
    }
    ui.add(Label::new(job).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_are_whole_in_the_three_languages() {
        for t in TOPICS {
            for (title, body) in [
                (t.title.es, t.body.es),
                (t.title.ca, t.body.ca),
                (t.title.en, t.body.en),
            ] {
                assert!(!title.is_empty() && !body.is_empty());
                assert_eq!(body.matches('`').count() % 2, 0, "{title}");
            }
            let items = |s: &str| s.matches("- ").count();
            assert_eq!(items(t.body.es), items(t.body.ca), "{}", t.title.es);
            assert_eq!(items(t.body.es), items(t.body.en), "{}", t.title.es);
        }
    }

    #[test]
    fn the_search_ignores_case_and_accents() {
        assert_eq!(matching("").len(), TOPICS.len());
        let first = tr(TOPICS[0].title).to_uppercase();
        assert!(matching(&first).contains(&0));
        assert!(matching("zzzz").is_empty());
    }
}
