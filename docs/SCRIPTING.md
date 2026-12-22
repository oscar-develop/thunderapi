# Scripts: what is supported

ThunderAPI runs pre-request, post-response and test scripts with Bruno's API, in an embedded JavaScript engine (Boa,
ECMAScript 2015 and later). Scripts written for Bruno run unchanged as long as they use what is listed here. Anything
missing fails with a clear message in the response's Tests tab instead of being skipped silently.

Scripts never read files, start programs or see the operating system. Each run has a time limit (Settings › Scripts and
privacy, 10 seconds by default) and limits on loops and recursion.

## Where scripts run

| | Supported |
|---|---|
| Collection, folder and request scripts, in Bruno's order | Yes |
| Before the request, after the response, tests | Yes |
| Assertions (`res.status eq 200`, `res.body.items length 3`…) | Yes |
| Response variables (`res.body.token` into `token`) | Yes |
| Runner: `bru.setNextRequest`, `bru.runner.skipRequest`, `bru.runner.stopExecution` | Yes |

## `req`

| | Supported |
|---|---|
| `req.getUrl()`, `req.setUrl(url)` | Yes |
| `req.getMethod()`, `req.setMethod(method)` | Yes |
| `req.getHeader(name)`, `req.getHeaders()`, `req.setHeader(name, value)`, `req.setHeaders(obj)`, `req.deleteHeader(name)`, `req.deleteHeaders(names)` | Yes |
| `req.getBody()`, `req.setBody(body)` (JSON bodies as objects) | Yes |
| `req.getTimeout()`, `req.setTimeout(ms)`, `req.setMaxRedirects(n)` | Yes |
| `req.getName()`, `req.getTags()`, `req.getAuthMode()` | Yes |
| `req.getExecutionMode()` (`standalone` or `runner`), `req.getExecutionPlatform()` (`app`) | Yes |
| `req.onFail(fn)` | Accepted, but the handler is not called yet |
| Properties `req.url`, `req.method`, `req.headers`, `req.body`, `req.timeout`, `req.name` | Yes |

## `res`

| | Supported |
|---|---|
| `res.getStatus()`, `res.getStatusText()`, `res.getHeader(name)`, `res.getHeaders()` | Yes |
| `res.getBody()`, `res.setBody(body)` (JSON bodies as objects) | Yes |
| `res.getResponseTime()`, `res.getUrl()`, `res.getSize()` | Yes |
| Properties `res.status`, `res.statusText`, `res.headers`, `res.body`, `res.responseTime` | Yes |
| `res('items[0].id')`: a query on the body | Yes |

## `bru`

| | Supported |
|---|---|
| `bru.getVar`, `setVar`, `hasVar`, `deleteVar`, `deleteAllVars`, `getAllVars` (runtime variables) | Yes |
| `bru.getEnvVar`, `setEnvVar`, `hasEnvVar`, `deleteEnvVar`, `getAllEnvVars`, `getEnvName` | Yes. Changes to environment variables are saved to the environment, secrets to the keyring |
| `bru.getGlobalEnvVar`, `setGlobalEnvVar`, `deleteGlobalEnvVar` | Yes. Changes last until ThunderAPI closes; the values in Settings stay as they are |
| `bru.getRequestVar`, `getFolderVar`, `getCollectionVar`, `getCollectionName` | Yes |
| `bru.getProcessEnv(name)`, `process.env.NAME` (from the collection's `.env`) | Yes |
| `bru.interpolate(text)` | Yes |
| `bru.sleep(ms)` | Yes |
| `bru.sendRequest(options, callback)` | Yes, unless turned off in Settings |
| `bru.runRequest(path)` | Yes, unless turned off in Settings |
| `bru.cookies.jar()`: `getCookie`, `getCookies`, `setCookie`, `setCookies`, `deleteCookie`, `deleteCookies`, `clear` | Yes |
| `bru.getTestResults()`, `bru.getAssertionResults()` | Yes |
| `bru.cwd()` | Returns the collection's folder; nothing can be read from it |

## Tests

| | Supported |
|---|---|
| `test(name, fn)`, async functions included | Yes |
| `expect(value)`: chai's BDD chains (`to`, `be`, `have`, `not`, `deep`, `own`, `nested`, `include`, `members`, `ordered`, `any`, `all`…) | Yes |
| Assertions: `equal`, `eql`, `above`, `below`, `least`, `most`, `within`, `closeTo`, `oneOf`, `match`, `string`, `property`, `keys`, `lengthOf`, `a`/`an`, `instanceOf`, `satisfy`, `throw`, `ok`, `true`, `false`, `null`, `undefined`, `NaN`, `exist`, `empty`, `finite` | Yes |
| `assert(value, message)` and the common `assert.*` functions | Yes |

## JavaScript and globals

| | Supported |
|---|---|
| Modern JavaScript: `let`/`const`, arrow functions, classes, destructuring, template strings, `async`/`await`, `Promise`, `Map`, `Set`, `JSON`, `Date`, `RegExp`, `Math` | Yes |
| `console.log`, `info`, `warn`, `error`, `debug` | Yes, shown in the response's Tests tab |
| `setTimeout`, `clearTimeout` | Yes |
| `setInterval` | No |
| `atob`, `btoa` | Yes |
| `require(...)`: npm modules and Node's built-ins (`fs`, `crypto`, `axios`, `lodash`, `moment`, `uuid`…) | Not yet |
| File system, child processes, the network outside `bru.sendRequest` | Never |
