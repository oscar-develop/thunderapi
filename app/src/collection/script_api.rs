//! What a script can use: every name with how it is written and what it does. The suggestions
//! while writing, the tooltips and the list under the editor come from here. A test checks it
//! against the real API.

use thunderapi_core::Text;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    /// What it hangs from: `req`, `bru.cookies.jar()`, or empty for the names of the first level.
    pub of: &'static str,
    /// Words between `expect(…)` and the check, only to show and insert it whole.
    pub lead: &'static str,
    pub name: &'static str,
    /// How it is called, empty for a property.
    pub args: &'static str,
    pub help: Text,
}

impl Entry {
    /// As it is shown in the list.
    pub fn shown(&self) -> String {
        match self.of {
            "" => format!("{}{}", self.name, self.args),
            "expect()" => format!("expect(x).{}{}{}", self.lead, self.name, self.args),
            of => format!("{of}.{}{}", self.name, self.args),
        }
    }

    /// What is written when it is chosen, with a `|` where the cursor goes.
    pub fn snippet(&self) -> String {
        match (self.of, self.name) {
            ("", "test") => return "test(\"|\", () => {\n  \n});".into(),
            ("bru", "sendRequest") => {
                return "sendRequest({\n  method: \"GET\",\n  url: \"|\",\n})".into();
            }
            _ => {}
        }
        let name = self.name;
        match self.args {
            "" => format!("{name}|"),
            "()" => format!("{name}()|"),
            args if args.starts_with("(\"") => format!("{name}(\"|\")"),
            _ => format!("{name}(|)"),
        }
    }

    /// The same, whole: for the list, that writes it wherever the cursor is.
    pub fn whole(&self) -> String {
        match self.of {
            "" => self.snippet(),
            "expect()" => format!("expect(res.body).{}{}", self.lead, self.snippet()),
            of => format!("{of}.{}", self.snippet()),
        }
    }
}

const fn e(
    of: &'static str,
    name: &'static str,
    args: &'static str,
    es: &'static str,
    ca: &'static str,
    en: &'static str,
) -> Entry {
    Entry {
        of,
        lead: "",
        name,
        args,
        help: Text::new(es, ca, en),
    }
}

/// A check of `expect(…)`.
const fn x(
    lead: &'static str,
    name: &'static str,
    args: &'static str,
    es: &'static str,
    ca: &'static str,
    en: &'static str,
) -> Entry {
    Entry {
        of: "expect()",
        lead,
        name,
        args,
        help: Text::new(es, ca, en),
    }
}

pub struct Group {
    pub title: Text,
    pub entries: &'static [Entry],
}

/// Words that only join `expect(…)` and the check.
pub const JOINING: &[&str] = &[
    "to", "be", "have", "not", "deep", "nested", "and", "any", "all",
];

pub const GROUPS: &[Group] = &[
    Group {
        title: Text::new("res: la respuesta", "res: la resposta", "res: the response"),
        entries: RES,
    },
    Group {
        title: Text::new("req: la petición", "req: la petició", "req: the request"),
        entries: REQ,
    },
    Group {
        title: Text::new("bru: variables", "bru: variables", "bru: variables"),
        entries: BRU_VARS,
    },
    Group {
        title: Text::new(
            "bru: peticiones, runner y cookies",
            "bru: peticions, runner i galetes",
            "bru: requests, runner and cookies",
        ),
        entries: BRU_MORE,
    },
    Group {
        title: Text::new("Tests", "Tests", "Tests"),
        entries: TESTS,
    },
    Group {
        title: Text::new("JavaScript", "JavaScript", "JavaScript"),
        entries: GLOBALS,
    },
];

#[rustfmt::skip]
const RES: &[Entry] = &[
    e("", "res", "", "La respuesta. No existe en los scripts de antes de la petición.", "La resposta. No existeix als scripts d'abans de la petició.", "The response. It doesn't exist in the scripts that run before the request."),
    e("res", "status", "", "El código de estado: 200, 404…", "El codi d'estat: 200, 404…", "The status code: 200, 404…"),
    e("res", "statusText", "", "El texto del estado: OK, Not Found…", "El text de l'estat: OK, Not Found…", "The text of the status: OK, Not Found…"),
    e("res", "body", "", "El cuerpo. Si es JSON ya es un objeto: res.body.items[0].id", "El cos. Si és JSON ja és un objecte: res.body.items[0].id", "The body. JSON is already an object: res.body.items[0].id"),
    e("res", "headers", "", "Las cabeceras, con los nombres en minúsculas.", "Les capçaleres, amb els noms en minúscules.", "The headers, with their names in lower case."),
    e("res", "responseTime", "", "Lo que ha tardado, en milisegundos.", "El que ha trigat, en mil·lisegons.", "How long it took, in milliseconds."),
    e("res", "url", "", "La dirección que ha respondido, tras las redirecciones.", "L'adreça que ha respost, després de les redireccions.", "The address that answered, after the redirects."),
    e("res", "getStatus", "()", "Lo mismo que res.status.", "El mateix que res.status.", "The same as res.status."),
    e("res", "getStatusText", "()", "Lo mismo que res.statusText.", "El mateix que res.statusText.", "The same as res.statusText."),
    e("res", "getHeader", "(\"name\")", "Una cabecera, sin distinguir mayúsculas.", "Una capçalera, sense distingir majúscules.", "One header, whatever its capitals."),
    e("res", "getHeaders", "()", "Todas las cabeceras.", "Totes les capçaleres.", "All the headers."),
    e("res", "getBody", "()", "El cuerpo, como objeto si es JSON.", "El cos, com a objecte si és JSON.", "The body, as an object if it is JSON."),
    e("res", "setBody", "(value)", "Cambia el cuerpo que se muestra y que ven los tests.", "Canvia el cos que es mostra i que veuen els tests.", "Changes the body that is shown and that the tests see."),
    e("res", "getResponseTime", "()", "Lo que ha tardado, en milisegundos.", "El que ha trigat, en mil·lisegons.", "How long it took, in milliseconds."),
    e("res", "getUrl", "()", "La dirección que ha respondido.", "L'adreça que ha respost.", "The address that answered."),
    e("res", "getSize", "()", "El tamaño en bytes: { body, headers, total }.", "La mida en bytes: { body, headers, total }.", "The size in bytes: { body, headers, total }."),
];

#[rustfmt::skip]
const REQ: &[Entry] = &[
    e("", "req", "", "La petición. Lo que cambies antes de enviarla es lo que se envía.", "La petició. El que canviïs abans d'enviar-la és el que s'envia.", "The request. What you change before it is sent is what is sent."),
    e("req", "url", "", "La dirección. Se puede leer y cambiar.", "L'adreça. Es pot llegir i canviar.", "The address. It can be read and changed."),
    e("req", "method", "", "El método: GET, POST… Se puede leer y cambiar.", "El mètode: GET, POST… Es pot llegir i canviar.", "The method: GET, POST… It can be read and changed."),
    e("req", "headers", "", "Las cabeceras, solo para leer. Para cambiarlas, req.setHeader.", "Les capçaleres, només per llegir. Per canviar-les, req.setHeader.", "The headers, only to read. To change them, req.setHeader."),
    e("req", "body", "", "El cuerpo, como objeto si es JSON. Se puede cambiar.", "El cos, com a objecte si és JSON. Es pot canviar.", "The body, as an object if it is JSON. It can be changed."),
    e("req", "timeout", "", "El tiempo máximo, en milisegundos.", "El temps màxim, en mil·lisegons.", "The time limit, in milliseconds."),
    e("req", "name", "", "El nombre de la petición.", "El nom de la petició.", "The name of the request."),
    e("req", "getUrl", "()", "La dirección, con sus {{variables}} sin sustituir.", "L'adreça, amb les seves {{variables}} sense substituir.", "The address, with its {{variables}} as written."),
    e("req", "setUrl", "(\"url\")", "Cambia la dirección.", "Canvia l'adreça.", "Changes the address."),
    e("req", "getMethod", "()", "El método.", "El mètode.", "The method."),
    e("req", "setMethod", "(\"POST\")", "Cambia el método.", "Canvia el mètode.", "Changes the method."),
    e("req", "getHeader", "(\"name\")", "Una cabecera de la petición.", "Una capçalera de la petició.", "One header of the request."),
    e("req", "getHeaders", "()", "Todas las cabeceras.", "Totes les capçaleres.", "All the headers."),
    e("req", "setHeader", "(\"name\", value)", "Añade una cabecera, o cambia la que ya hay.", "Afegeix una capçalera, o canvia la que ja hi ha.", "Adds a header, or changes the one there is."),
    e("req", "setHeaders", "({ name: value })", "Añade o cambia varias a la vez.", "Afegeix o canvia unes quantes alhora.", "Adds or changes several at once."),
    e("req", "deleteHeader", "(\"name\")", "Quita una cabecera.", "Treu una capçalera.", "Removes a header."),
    e("req", "deleteHeaders", "([\"a\", \"b\"])", "Quita varias cabeceras.", "Treu unes quantes capçaleres.", "Removes several headers."),
    e("req", "getBody", "()", "El cuerpo, como objeto si es JSON. Con { raw: true }, el texto.", "El cos, com a objecte si és JSON. Amb { raw: true }, el text.", "The body, as an object if it is JSON. With { raw: true }, the text."),
    e("req", "setBody", "(value)", "Cambia el cuerpo. Un objeto se envía como JSON.", "Canvia el cos. Un objecte s'envia com a JSON.", "Changes the body. An object is sent as JSON."),
    e("req", "getTimeout", "()", "El tiempo máximo, en milisegundos.", "El temps màxim, en mil·lisegons.", "The time limit, in milliseconds."),
    e("req", "setTimeout", "(5000)", "Cambia el tiempo máximo, en milisegundos.", "Canvia el temps màxim, en mil·lisegons.", "Changes the time limit, in milliseconds."),
    e("req", "setMaxRedirects", "(5)", "Cuántas redirecciones se siguen como mucho.", "Quantes redireccions se segueixen com a màxim.", "How many redirects are followed at most."),
    e("req", "getName", "()", "El nombre de la petición.", "El nom de la petició.", "The name of the request."),
    e("req", "getTags", "()", "La lista de sus etiquetas.", "La llista de les seves etiquetes.", "The list of its tags."),
    e("req", "getAuthMode", "()", "El tipo de autenticación: bearer, basic, none…", "El tipus d'autenticació: bearer, basic, none…", "The kind of authentication: bearer, basic, none…"),
    e("req", "getExecutionMode", "()", "\"runner\" si la ejecuta el runner; si no, \"standalone\".", "\"runner\" si l'executa el runner; si no, \"standalone\".", "\"runner\" when the runner sends it; otherwise \"standalone\"."),
    e("req", "getExecutionPlatform", "()", "Siempre \"app\".", "Sempre \"app\".", "Always \"app\"."),
    e("req", "onFail", "(fn)", "Se acepta por compatibilidad con Bruno, pero aún no se llama.", "S'accepta per compatibilitat amb Bruno, però encara no es crida.", "Accepted to be compatible with Bruno, but not called yet."),
];

#[rustfmt::skip]
const BRU_VARS: &[Entry] = &[
    e("", "bru", "", "Variables, otras peticiones, el runner y las cookies.", "Variables, altres peticions, el runner i les galetes.", "Variables, other requests, the runner and the cookies."),
    e("bru", "setVar", "(\"name\", value)", "Guarda un valor para las siguientes peticiones, hasta cerrar la app. Se usa con {{name}}.", "Desa un valor per a les peticions següents, fins que es tanca l'app. Es fa servir amb {{name}}.", "Keeps a value for the next requests, until the app closes. Used as {{name}}."),
    e("bru", "getVar", "(\"name\")", "Lee un valor guardado con setVar.", "Llegeix un valor desat amb setVar.", "Reads a value kept with setVar."),
    e("bru", "hasVar", "(\"name\")", "Si existe ese valor.", "Si existeix aquest valor.", "Whether that value exists."),
    e("bru", "deleteVar", "(\"name\")", "Borra ese valor.", "Esborra aquest valor.", "Deletes that value."),
    e("bru", "deleteAllVars", "()", "Borra todos los guardados con setVar.", "Esborra tots els desats amb setVar.", "Deletes everything kept with setVar."),
    e("bru", "getAllVars", "()", "Todos los guardados con setVar.", "Tots els desats amb setVar.", "Everything kept with setVar."),
    e("bru", "getEnvVar", "(\"name\")", "Lee una variable del entorno elegido.", "Llegeix una variable de l'entorn triat.", "Reads a variable of the environment chosen."),
    e("bru", "setEnvVar", "(\"name\", value)", "Cambia una variable del entorno elegido.", "Canvia una variable de l'entorn triat.", "Changes a variable of the environment chosen."),
    e("bru", "hasEnvVar", "(\"name\")", "Si el entorno la tiene.", "Si l'entorn la té.", "Whether the environment has it."),
    e("bru", "deleteEnvVar", "(\"name\")", "Quita una variable del entorno.", "Treu una variable de l'entorn.", "Removes a variable from the environment."),
    e("bru", "getAllEnvVars", "()", "Todas las variables del entorno.", "Totes les variables de l'entorn.", "All the variables of the environment."),
    e("bru", "getEnvName", "()", "El nombre del entorno elegido.", "El nom de l'entorn triat.", "The name of the environment chosen."),
    e("bru", "getGlobalEnvVar", "(\"name\")", "Lee una variable global (Ajustes).", "Llegeix una variable global (Configuració).", "Reads a global variable (Settings)."),
    e("bru", "setGlobalEnvVar", "(\"name\", value)", "Cambia una variable global hasta cerrar la app.", "Canvia una variable global fins que es tanca l'app.", "Changes a global variable until the app closes."),
    e("bru", "deleteGlobalEnvVar", "(\"name\")", "Quita una variable global hasta cerrar la app.", "Treu una variable global fins que es tanca l'app.", "Removes a global variable until the app closes."),
    e("bru", "getRequestVar", "(\"name\")", "Lee una variable de la petición.", "Llegeix una variable de la petició.", "Reads a variable of the request."),
    e("bru", "getFolderVar", "(\"name\")", "Lee una variable de la carpeta.", "Llegeix una variable de la carpeta.", "Reads a variable of the folder."),
    e("bru", "getCollectionVar", "(\"name\")", "Lee una variable de la colección.", "Llegeix una variable de la col·lecció.", "Reads a variable of the collection."),
    e("bru", "getCollectionName", "()", "El nombre de la colección.", "El nom de la col·lecció.", "The name of the collection."),
    e("bru", "getOauth2CredentialVar", "(\"$oauth2.id.access_token\")", "Un dato del token de OAuth 2.0 que se ha pedido.", "Una dada del token d'OAuth 2.0 que s'ha demanat.", "A piece of the OAuth 2.0 token that was fetched."),
    e("bru", "getProcessEnv", "(\"NAME\")", "Lee una variable del archivo .env de la colección.", "Llegeix una variable del fitxer .env de la col·lecció.", "Reads a variable of the collection's .env file."),
    e("bru", "interpolate", "(\"{{name}}\")", "Sustituye las {{variables}} de un texto, también las dinámicas como {{$randomUUID}}.", "Substitueix les {{variables}} d'un text, també les dinàmiques com {{$randomUUID}}.", "Replaces the {{variables}} of a text, also the dynamic ones such as {{$randomUUID}}."),
];

#[rustfmt::skip]
const BRU_MORE: &[Entry] = &[
    e("bru", "sendRequest", "({ method, url, headers, data })", "Envía otra petición: const r = await bru.sendRequest({…}). La respuesta está en r.data y r.status.", "Envia una altra petició: const r = await bru.sendRequest({…}). La resposta és a r.data i r.status.", "Sends another request: const r = await bru.sendRequest({…}). The answer is in r.data and r.status."),
    e("bru", "runRequest", "(\"folder/name\")", "Envía otra petición de la colección y espera su respuesta, con await.", "Envia una altra petició de la col·lecció i n'espera la resposta, amb await.", "Sends another request of the collection and waits for its answer, with await."),
    e("bru", "sleep", "(1000)", "Espera esos milisegundos: await bru.sleep(1000).", "Espera aquests mil·lisegons: await bru.sleep(1000).", "Waits those milliseconds: await bru.sleep(1000)."),
    e("bru", "setNextRequest", "(\"name\")", "En el runner, qué petición va después. Con null, se acaba.", "Al runner, quina petició va després. Amb null, s'acaba.", "In the runner, which request goes next. With null, it ends."),
    e("bru", "runner", "", "Lo que se le puede pedir al runner.", "El que es pot demanar al runner.", "What the runner can be asked."),
    e("bru.runner", "skipRequest", "()", "Antes de la petición: no la envía y sigue con la siguiente.", "Abans de la petició: no l'envia i segueix amb la següent.", "Before the request: it is not sent and the next one goes on."),
    e("bru.runner", "stopExecution", "()", "Para la ejecución del runner.", "Atura l'execució del runner.", "Stops the run."),
    e("bru.runner", "setNextRequest", "(\"name\")", "Lo mismo que bru.setNextRequest.", "El mateix que bru.setNextRequest.", "The same as bru.setNextRequest."),
    e("bru", "cookies", "", "Las cookies guardadas: bru.cookies.jar().", "Les galetes desades: bru.cookies.jar().", "The cookies kept: bru.cookies.jar()."),
    e("bru.cookies", "jar", "()", "Las cookies guardadas, para leerlas y cambiarlas. Todo se espera con await.", "Les galetes desades, per llegir-les i canviar-les. Tot s'espera amb await.", "The cookies kept, to read and change them. All of it is waited for with await."),
    e("bru.cookies.jar()", "getCookie", "(\"url\", \"name\")", "Una cookie de esa dirección.", "Una galeta d'aquesta adreça.", "One cookie of that address."),
    e("bru.cookies.jar()", "getCookies", "(\"url\")", "Todas las de esa dirección.", "Totes les d'aquesta adreça.", "All the ones of that address."),
    e("bru.cookies.jar()", "setCookie", "(\"url\", \"name\", \"value\")", "Guarda una cookie.", "Desa una galeta.", "Keeps a cookie."),
    e("bru.cookies.jar()", "setCookies", "(\"url\", [{ key, value }])", "Guarda varias cookies.", "Desa unes quantes galetes.", "Keeps several cookies."),
    e("bru.cookies.jar()", "deleteCookie", "(\"url\", \"name\")", "Borra una cookie.", "Esborra una galeta.", "Deletes a cookie."),
    e("bru.cookies.jar()", "deleteCookies", "(\"url\")", "Borra todas las de esa dirección.", "Esborra totes les d'aquesta adreça.", "Deletes all the ones of that address."),
    e("bru.cookies.jar()", "clear", "()", "Borra todas las cookies.", "Esborra totes les galetes.", "Deletes every cookie."),
    e("bru", "getTestResults", "()", "Los resultados de los tests hasta ahora.", "Els resultats dels tests fins ara.", "The results of the tests so far."),
    e("bru", "getAssertionResults", "()", "Los resultados de las aserciones.", "Els resultats de les assercions.", "The results of the assertions."),
    e("bru", "cwd", "()", "La carpeta de la colección. Los scripts no pueden leer archivos.", "La carpeta de la col·lecció. Els scripts no poden llegir fitxers.", "The folder of the collection. Scripts can't read files."),
];

#[rustfmt::skip]
const TESTS: &[Entry] = &[
    e("", "test", "(\"name\", () => { … })", "Una prueba con nombre. Falla si algo de dentro falla. Puede ser async.", "Una prova amb nom. Falla si alguna cosa de dins falla. Pot ser async.", "A named test. It fails if anything inside fails. It can be async."),
    e("", "expect", "(value)", "Empieza una comprobación: expect(res.status).to.equal(200)", "Comença una comprovació: expect(res.status).to.equal(200)", "Starts a check: expect(res.status).to.equal(200)"),
    x("to.", "equal", "(200)", "Es exactamente ese valor.", "És exactament aquest valor.", "It is exactly that value."),
    x("to.", "eql", "({ a: 1 })", "Tiene el mismo contenido. Para objetos y listas.", "Té el mateix contingut. Per a objectes i llistes.", "It has the same content. For objects and lists."),
    x("to.", "not", "", "Lo contrario de lo que sigue: expect(x).to.not.equal(1)", "El contrari del que segueix: expect(x).to.not.equal(1)", "The opposite of what follows: expect(x).to.not.equal(1)"),
    x("to.", "include", "(\"text\")", "Un texto o una lista que contiene eso.", "Un text o una llista que conté això.", "A text or a list with that in it."),
    x("to.", "match", "(/^a.*z$/)", "Un texto que cumple la expresión regular.", "Un text que compleix l'expressió regular.", "A text that fits the regular expression."),
    x("to.have.", "property", "(\"name\")", "Un objeto con esa propiedad. Con un segundo valor, que además valga eso.", "Un objecte amb aquesta propietat. Amb un segon valor, que a més valgui això.", "An object with that property. With a second value, that it is worth that too."),
    x("to.have.", "keys", "(\"a\", \"b\")", "Un objeto con esas claves.", "Un objecte amb aquestes claus.", "An object with those keys."),
    x("to.have.", "lengthOf", "(3)", "Una lista o un texto de esa longitud.", "Una llista o un text d'aquesta longitud.", "A list or a text of that length."),
    x("to.have.", "members", "([1, 2])", "Una lista con esos elementos, en cualquier orden.", "Una llista amb aquests elements, en qualsevol ordre.", "A list with those items, in any order."),
    x("to.be.", "a", "(\"string\")", "De ese tipo: string, number, boolean, object, array…", "D'aquest tipus: string, number, boolean, object, array…", "Of that type: string, number, boolean, object, array…"),
    x("to.be.", "an", "(\"array\")", "Lo mismo que a.", "El mateix que a.", "The same as a."),
    x("to.be.", "above", "(0)", "Mayor que.", "Més gran que.", "Greater than."),
    x("to.be.", "below", "(500)", "Menor que.", "Més petit que.", "Less than."),
    x("to.be.at.", "least", "(1)", "Mayor o igual que.", "Més gran o igual que.", "Greater than or equal to."),
    x("to.be.at.", "most", "(10)", "Menor o igual que.", "Més petit o igual que.", "Less than or equal to."),
    x("to.be.", "within", "(200, 299)", "Entre esos dos, incluidos.", "Entre aquests dos, inclosos.", "Between those two, both included."),
    x("to.be.", "closeTo", "(1.5, 0.1)", "Cerca de ese número, con ese margen.", "A prop d'aquest número, amb aquest marge.", "Near that number, by that margin."),
    x("to.be.", "oneOf", "([200, 201])", "Uno de la lista.", "Un de la llista.", "One of the list."),
    x("to.be.", "ok", "", "Un valor que cuenta como verdadero.", "Un valor que compta com a cert.", "A value that counts as true."),
    x("to.be.", "true", "", "Es true.", "És true.", "It is true."),
    x("to.be.", "false", "", "Es false.", "És false.", "It is false."),
    x("to.be.", "null", "", "Es null.", "És null.", "It is null."),
    x("to.be.", "undefined", "", "No está definido.", "No està definit.", "It is not defined."),
    x("to.be.", "empty", "", "Una lista, texto u objeto vacío.", "Una llista, text o objecte buit.", "An empty list, text or object."),
    x("to.", "exist", "", "Ni null ni undefined.", "Ni null ni undefined.", "Neither null nor undefined."),
    x("to.", "satisfy", "((v) => v > 0)", "La función devuelve true con ese valor.", "La funció retorna true amb aquest valor.", "The function returns true with that value."),
    x("to.", "throw", "()", "La función da un error.", "La funció dona un error.", "The function fails."),
    e("", "assert", "(value, \"message\")", "Falla si el valor no cuenta como verdadero.", "Falla si el valor no compta com a cert.", "Fails if the value doesn't count as true."),
    e("assert", "equal", "(a, b)", "Son iguales.", "Són iguals.", "They are equal."),
    e("assert", "strictEqual", "(a, b)", "Son iguales y del mismo tipo.", "Són iguals i del mateix tipus.", "They are equal and of the same type."),
    e("assert", "deepEqual", "(a, b)", "Tienen el mismo contenido.", "Tenen el mateix contingut.", "They have the same content."),
    e("assert", "include", "(list, value)", "La lista o el texto lo contiene.", "La llista o el text ho conté.", "The list or the text has it."),
    e("assert", "isArray", "(value)", "Es una lista.", "És una llista.", "It is a list."),
    e("assert", "fail", "(\"message\")", "Falla siempre, con ese mensaje.", "Falla sempre, amb aquest missatge.", "Always fails, with that message."),
];

#[rustfmt::skip]
const GLOBALS: &[Entry] = &[
    e("", "console", "", "Escribe mensajes que se ven en la pestaña Tests de la respuesta.", "Escriu missatges que es veuen a la pestanya Tests de la resposta.", "Writes messages, seen in the Tests tab of the response."),
    e("console", "log", "(value)", "Escribe un mensaje o un valor.", "Escriu un missatge o un valor.", "Writes a message or a value."),
    e("console", "warn", "(value)", "Igual, como aviso.", "Igual, com a avís.", "The same, as a warning."),
    e("console", "error", "(value)", "Igual, como error.", "Igual, com a error.", "The same, as an error."),
    e("", "JSON", "", "Convierte entre texto y objetos.", "Converteix entre text i objectes.", "Turns text into objects and back."),
    e("JSON", "parse", "(text)", "De texto a objeto.", "De text a objecte.", "From text to object."),
    e("JSON", "stringify", "(value)", "De objeto a texto.", "D'objecte a text.", "From object to text."),
    e("", "Date", "", "Fechas: new Date().toISOString(), Date.now()", "Dates: new Date().toISOString(), Date.now()", "Dates: new Date().toISOString(), Date.now()"),
    e("Date", "now", "()", "Los milisegundos desde 1970.", "Els mil·lisegons des de 1970.", "The milliseconds since 1970."),
    e("", "Math", "", "Cálculos: Math.round(x), Math.random()…", "Càlculs: Math.round(x), Math.random()…", "Calculations: Math.round(x), Math.random()…"),
    e("Math", "random", "()", "Un número al azar entre 0 y 1.", "Un número a l'atzar entre 0 i 1.", "A random number between 0 and 1."),
    e("Math", "floor", "(x)", "Quita los decimales.", "Treu els decimals.", "Drops the decimals."),
    e("Math", "round", "(x)", "Redondea.", "Arrodoneix.", "Rounds."),
    e("", "btoa", "(\"text\")", "Codifica en base64.", "Codifica en base64.", "Encodes in base64."),
    e("", "atob", "(\"base64\")", "Descodifica base64.", "Descodifica base64.", "Decodes base64."),
    e("", "setTimeout", "(fn, 1000)", "Llama a la función pasados esos milisegundos.", "Crida la funció passats aquests mil·lisegons.", "Calls the function after those milliseconds."),
];

/// The words of JavaScript that are suggested.
pub const WORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "catch",
    "const",
    "continue",
    "else",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "let",
    "new",
    "null",
    "return",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "while",
];

pub struct Example {
    pub title: Text,
    /// It reads the response.
    pub after: bool,
    pub code: &'static str,
}

pub const EXAMPLES: &[Example] = &[
    Example {
        title: Text::new(
            "Guardar el token de la respuesta",
            "Desar el token de la resposta",
            "Keep the token of the response",
        ),
        after: true,
        code: "bru.setEnvVar(\"token\", res.body.token);\n",
    },
    Example {
        title: Text::new(
            "Comprobar el estado y el tiempo",
            "Comprovar l'estat i el temps",
            "Check the status and the time",
        ),
        after: true,
        code: "test(\"answers well\", () => {\n  expect(res.status).to.equal(200);\n  expect(res.responseTime).to.be.below(1000);\n});\n",
    },
    Example {
        title: Text::new(
            "Comprobar una lista del cuerpo",
            "Comprovar una llista del cos",
            "Check a list in the body",
        ),
        after: true,
        code: "test(\"has items\", () => {\n  expect(res.body).to.be.an(\"array\");\n  expect(res.body).to.not.be.empty;\n  expect(res.body[0]).to.have.property(\"id\");\n});\n",
    },
    Example {
        title: Text::new(
            "Ver un valor en la pestaña Tests",
            "Veure un valor a la pestanya Tests",
            "See a value in the Tests tab",
        ),
        after: true,
        code: "console.log(res.status, res.body);\n",
    },
    Example {
        title: Text::new(
            "Añadir una cabecera con la fecha",
            "Afegir una capçalera amb la data",
            "Add a header with the date",
        ),
        after: false,
        code: "req.setHeader(\"X-Date\", new Date().toISOString());\n",
    },
    Example {
        title: Text::new(
            "Cambiar un campo del cuerpo JSON",
            "Canviar un camp del cos JSON",
            "Change a field of the JSON body",
        ),
        after: false,
        code: "const body = req.getBody();\nbody.id = bru.interpolate(\"{{$randomUUID}}\");\nreq.setBody(body);\n",
    },
    Example {
        title: Text::new(
            "Pedir un token antes de enviar",
            "Demanar un token abans d'enviar",
            "Ask for a token before sending",
        ),
        after: false,
        code: "const r = await bru.sendRequest({\n  method: \"POST\",\n  url: bru.interpolate(\"{{baseUrl}}/login\"),\n  data: { user: bru.getEnvVar(\"user\"), password: bru.getEnvVar(\"password\") },\n});\nreq.setHeader(\"Authorization\", `Bearer ${r.data.token}`);\n",
    },
    Example {
        title: Text::new(
            "Saltar la petición si falta una variable",
            "Saltar la petició si falta una variable",
            "Skip the request when a variable is missing",
        ),
        after: false,
        code: "if (!bru.getEnvVar(\"token\")) {\n  bru.runner.skipRequest();\n}\n",
    },
];

/// Every entry, in the order of the list.
pub fn entries() -> impl Iterator<Item = &'static Entry> {
    GROUPS.iter().flat_map(|g| g.entries)
}
