// The scripting API of ThunderAPI, compatible with Bruno's: `req`, `res`, `bru`, `test`, `expect`,
// `assert` and `console`. The state comes from Rust as JSON in `__stateText` and goes back the same
// way; `__host(op, json)` asks Rust for what JavaScript can't do here (network, time, cookies).
'use strict';

const __s = JSON.parse(__stateText);
const __pending = [];
const __timers = [];
let __timerId = 0;
let __clock = 0;

const __hasOwn = (o, k) => Object.prototype.hasOwnProperty.call(o, k);

const __call = (op, arg) => {
  const text = __host(op, JSON.stringify(arg === undefined ? null : arg));
  return text === undefined || text === '' ? undefined : JSON.parse(text);
};

const __err = (e) => {
  if (e === undefined || e === null) return String(e);
  if (typeof e === 'object' && e.message !== undefined) {
    return (e.name && e.name !== 'Error' && e.name !== 'AssertionError' ? e.name + ': ' : '') + e.message;
  }
  return String(e);
};

const __fmt = (v) => {
  if (typeof v === 'string') return v;
  if (v === undefined) return 'undefined';
  if (typeof v === 'function') return '[Function]';
  if (v instanceof Error) return __err(v);
  try {
    const t = JSON.stringify(v, null, 2);
    return t === undefined ? String(v) : t;
  } catch (e) {
    return String(v);
  }
};

const __show = (v) => {
  if (typeof v === 'string') return JSON.stringify(v);
  if (v === undefined) return 'undefined';
  if (typeof v === 'function') return '[Function]';
  if (typeof v === 'number' && isNaN(v)) return 'NaN';
  try {
    const t = JSON.stringify(v);
    return t === undefined ? String(v) : t;
  } catch (e) {
    return String(v);
  }
};

globalThis.console = {};
for (const level of ['log', 'info', 'warn', 'error', 'debug']) {
  globalThis.console[level] = (...args) => {
    __s.logs.push({ level, text: args.map(__fmt).join(' ') });
  };
}

// ------------------------------------------------------------------ timers

globalThis.setTimeout = (fn, ms, ...args) => {
  const id = ++__timerId;
  __timers.push({ id, at: __clock + Math.max(0, Number(ms) || 0), fn, args });
  return id;
};
globalThis.clearTimeout = (id) => {
  const i = __timers.findIndex((t) => t.id === id);
  if (i >= 0) __timers.splice(i, 1);
};
globalThis.setInterval = () => {
  throw new Error('setInterval is not available in scripts');
};
globalThis.clearInterval = () => {};

// Rust calls this when nothing else is left to run: fires the next timer, after waiting for it.
const __fireTimer = () => {
  if (__timers.length === 0) return false;
  __timers.sort((a, b) => a.at - b.at || a.id - b.id);
  const t = __timers.shift();
  if (t.at > __clock) {
    __call('sleep', { ms: t.at - __clock });
    __clock = t.at;
  }
  try {
    t.fn(...t.args);
  } catch (e) {
    console.error(__err(e));
  }
  return true;
};

// ------------------------------------------------------------------ base64

const __b64chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
globalThis.btoa = (input) => {
  const s = String(input);
  let out = '';
  for (let i = 0; i < s.length; i += 3) {
    const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
    if (a > 255 || b > 255 || c > 255) throw new Error('btoa: the text has characters outside Latin-1');
    const n = (a << 16) | ((b || 0) << 8) | (c || 0);
    out += __b64chars[(n >> 18) & 63] + __b64chars[(n >> 12) & 63];
    out += i + 1 < s.length ? __b64chars[(n >> 6) & 63] : '=';
    out += i + 2 < s.length ? __b64chars[n & 63] : '=';
  }
  return out;
};
globalThis.atob = (input) => {
  const s = String(input).replace(/[\s=]/g, '');
  let out = '';
  let buffer = 0, bits = 0;
  for (const ch of s) {
    const v = __b64chars.indexOf(ch);
    if (v < 0) throw new Error('atob: not valid base64');
    buffer = (buffer << 6) | v;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out += String.fromCharCode((buffer >> bits) & 255);
    }
  }
  return out;
};

globalThis.require = (name) => {
  throw new Error(`require('${name}') is not available in ThunderAPI scripts yet`);
};

// ------------------------------------------------------------------ variables

const __layers = () => {
  const v = __s.vars;
  return [v.runtime, v.request, v.folder, v.environment, v.collection, v.global];
};

const __lookup = (name) => {
  for (const layer of __layers()) {
    if (__hasOwn(layer, name)) return layer[name];
  }
  return undefined;
};

const __text = (v) => (typeof v === 'string' ? v : v === undefined ? '' : JSON.stringify(v));

const __validName = (name) => {
  if (typeof name !== 'string' || !/^[\w.-]+$/.test(name)) {
    throw new Error(`"${name}" is not a valid variable name: use letters, digits, "-", "_" and "."`);
  }
};

const __processEnv = (name) => {
  if (__hasOwn(__s.vars.dotenv, name)) return __s.vars.dotenv[name];
  return __call('env', { name });
};

const __interpolate = (input) => {
  if (input === null || input === undefined) return input;
  if (typeof input === 'object') {
    return JSON.parse(__interpolate(JSON.stringify(input)));
  }
  let text = String(input);
  for (let level = 0; level < 10; level++) {
    let replaced = false;
    text = text.replace(/\{\{([^{}]+)\}\}/g, (whole, raw) => {
      const name = raw.trim();
      let value;
      if (name.startsWith('process.env.')) value = __processEnv(name.slice(12));
      else if (name.startsWith('$')) value = __call('dynamic', { name: name.slice(1) });
      else value = __lookup(name);
      if (value === undefined || value === null) return whole;
      replaced = true;
      return __text(value);
    });
    if (!replaced) break;
  }
  return text;
};

globalThis.process = {
  env: new Proxy(
    {},
    {
      get: (_, name) => (typeof name === 'string' ? __processEnv(name) : undefined),
      has: (_, name) => typeof name === 'string' && __processEnv(name) !== undefined,
    },
  ),
};

// ------------------------------------------------------------------ req

const __headerIndex = (name) =>
  __s.req.headers.findIndex(([k]) => k.toLowerCase() === String(name).toLowerCase());

const __bodyValue = () => {
  const b = __s.req.body;
  switch (b.mode) {
    case 'raw':
      if (b.kind === 'json') {
        try {
          return JSON.parse(b.text);
        } catch (e) {
          return b.text;
        }
      }
      return b.text;
    case 'form':
      return Object.fromEntries(b.fields);
    case 'multipart':
      return b.fields.map((f) => ({ name: f.name, value: f.value, type: f.file ? 'file' : 'text' }));
    case 'file':
      return { path: b.path, contentType: b.content_type };
    case 'graphql': {
      let variables = b.variables;
      try {
        variables = b.variables.trim() ? JSON.parse(b.variables) : {};
      } catch (e) {}
      return { query: b.query, variables };
    }
    default:
      return undefined;
  }
};

const __setBody = (value) => {
  const b = __s.req.body;
  if (b.mode === 'form' && value && typeof value === 'object') {
    __s.req.body = { mode: 'form', fields: Object.entries(value).map(([k, v]) => [k, __text(v)]) };
  } else if (b.mode === 'graphql' && value && typeof value === 'object') {
    __s.req.body = {
      mode: 'graphql',
      query: value.query === undefined ? b.query : String(value.query),
      variables: value.variables === undefined ? b.variables : JSON.stringify(value.variables, null, 2),
    };
  } else if (typeof value === 'string') {
    __s.req.body = { mode: 'raw', kind: b.mode === 'raw' ? b.kind : 'text', text: value };
  } else if (value === undefined || value === null) {
    __s.req.body = { mode: 'none' };
  } else {
    __s.req.body = { mode: 'raw', kind: 'json', text: JSON.stringify(value) };
  }
};

globalThis.req = {
  get url() { return __s.req.url; },
  set url(v) { __s.req.url = String(v); },
  get method() { return __s.req.method; },
  set method(v) { __s.req.method = String(v).toUpperCase(); },
  get headers() { return Object.fromEntries(__s.req.headers.map(([k, v]) => [k.toLowerCase(), v])); },
  get body() { return __bodyValue(); },
  set body(v) { __setBody(v); },
  get timeout() { return __s.req.timeoutMs; },
  get name() { return __s.req.name; },
  getUrl() { return __s.req.url; },
  setUrl(url) { __s.req.url = String(url); },
  getMethod() { return __s.req.method; },
  setMethod(method) { __s.req.method = String(method).toUpperCase(); },
  getName() { return __s.req.name; },
  getTags() { return [...__s.req.tags]; },
  getAuthMode() { return __s.req.authMode; },
  getHeader(name) {
    const i = __headerIndex(name);
    return i >= 0 ? __s.req.headers[i][1] : undefined;
  },
  getHeaders() { return this.headers; },
  setHeader(name, value) {
    const i = __headerIndex(name);
    if (i >= 0) __s.req.headers[i] = [__s.req.headers[i][0], __text(value)];
    else __s.req.headers.push([String(name), __text(value)]);
  },
  setHeaders(headers) {
    for (const [k, v] of Object.entries(headers || {})) this.setHeader(k, v);
  },
  deleteHeader(name) {
    __s.req.headers = __s.req.headers.filter(([k]) => k.toLowerCase() !== String(name).toLowerCase());
  },
  deleteHeaders(names) {
    for (const n of names || []) this.deleteHeader(n);
  },
  getBody(options) {
    const b = __s.req.body;
    if (options && options.raw && b.mode === 'raw') return b.text;
    return __bodyValue();
  },
  setBody(value) { __setBody(value); },
  getTimeout() { return __s.req.timeoutMs; },
  setTimeout(ms) { __s.req.timeoutMs = Math.max(0, Number(ms) || 0); },
  setMaxRedirects(n) { __s.req.maxRedirects = Math.max(0, Number(n) || 0); },
  getExecutionMode() { return __s.mode; },
  getExecutionPlatform() { return 'app'; },
  onFail() {},
};

// ------------------------------------------------------------------ res

const __path = (data, path) => {
  if (path === undefined || path === null || path === '') return data;
  const tokens = [];
  const re = /\.\.([^.[\]]+)|\.?([^.[\]]+)|\[(\d+|'[^']*'|"[^"]*"|\*)\]/g;
  let m;
  while ((m = re.exec(String(path))) !== null) {
    if (m[1] !== undefined) tokens.push({ deep: m[1] });
    else if (m[2] !== undefined) tokens.push({ key: m[2] });
    else {
      const k = m[3];
      tokens.push(k === '*' ? { all: true } : /^\d+$/.test(k) ? { key: Number(k) } : { key: k.slice(1, -1) });
    }
  }
  let current = [data];
  let many = false;
  for (const t of tokens) {
    const next = [];
    for (const item of current) {
      if (item === null || item === undefined) continue;
      if (t.deep !== undefined) {
        many = true;
        const walk = (v) => {
          if (v === null || typeof v !== 'object') return;
          if (!Array.isArray(v) && __hasOwn(v, t.deep)) next.push(v[t.deep]);
          for (const child of Array.isArray(v) ? v : Object.values(v)) walk(child);
        };
        walk(item);
      } else if (t.all) {
        many = true;
        next.push(...(Array.isArray(item) ? item : Object.values(item)));
      } else if (Array.isArray(item) && typeof t.key === 'string' && !/^\d+$/.test(t.key)) {
        many = true;
        for (const el of item) if (el !== null && typeof el === 'object' && __hasOwn(el, t.key)) next.push(el[t.key]);
      } else if (typeof item === 'object' && t.key in Object(item)) {
        next.push(item[t.key]);
      }
    }
    current = next;
  }
  return many ? current : current[0];
};

const __res = __s.res;
globalThis.res = function (path) {
  return __path(__res ? __res.body : undefined, path);
};
if (__res) {
  Object.defineProperties(globalThis.res, {
    status: { get: () => __res.status },
    statusText: { get: () => __res.statusText },
    headers: { get: () => __res.headers },
    body: { get: () => __res.body, set: (v) => { __res.body = v; __res.bodyChanged = true; } },
    responseTime: { get: () => __res.responseTime },
    url: { get: () => __res.url },
  });
}
Object.assign(globalThis.res, {
  getStatus: () => __res && __res.status,
  getStatusText: () => __res && __res.statusText,
  getHeader: (name) => (__res ? __res.headers[String(name).toLowerCase()] : undefined),
  getHeaders: () => __res && __res.headers,
  getBody: () => __res && __res.body,
  setBody: (v) => {
    if (__res) {
      __res.body = v;
      __res.bodyChanged = true;
    }
  },
  getResponseTime: () => __res && __res.responseTime,
  getUrl: () => __res && __res.url,
  getSize: () => (__res ? { body: __res.size, headers: 0, total: __res.size } : undefined),
});

// ------------------------------------------------------------------ bru

const __outResponse = (r) => ({
  status: r.status,
  statusText: r.statusText,
  headers: r.headers,
  data: r.body,
  body: r.body,
  responseTime: r.responseTime,
});

globalThis.bru = {
  interpolate: (v) => __interpolate(v),
  getEnvName: () => __s.vars.envName || undefined,
  getCollectionName: () => __s.vars.collectionName,
  cwd: () => __s.vars.cwd,
  getProcessEnv: (name) => __processEnv(name),

  getEnvVar: (name) => __s.vars.environment[name],
  hasEnvVar: (name) => __hasOwn(__s.vars.environment, name),
  setEnvVar: (name, value, options) => {
    __validName(name);
    __s.vars.environment[name] = value;
    __s.envChanges[name] = { value: __text(value), persist: !!(options && options.persist) };
  },
  deleteEnvVar: (name) => {
    delete __s.vars.environment[name];
    __s.envChanges[name] = { deleted: true };
  },
  getAllEnvVars: () => ({ ...__s.vars.environment }),

  getGlobalEnvVar: (name) => __s.vars.global[name],
  setGlobalEnvVar: (name, value) => {
    __validName(name);
    __s.vars.global[name] = value;
    __s.globalChanges[name] = { value: __text(value) };
  },
  deleteGlobalEnvVar: (name) => {
    delete __s.vars.global[name];
    __s.globalChanges[name] = { deleted: true };
  },

  getVar: (name) => __s.vars.runtime[name],
  hasVar: (name) => __hasOwn(__s.vars.runtime, name),
  setVar: (name, value) => {
    __validName(name);
    __s.vars.runtime[name] = value === undefined ? null : value;
  },
  deleteVar: (name) => {
    delete __s.vars.runtime[name];
  },
  deleteAllVars: () => {
    __s.vars.runtime = {};
  },
  getAllVars: () => ({ ...__s.vars.runtime }),

  getRequestVar: (name) => __s.vars.request[name],
  getFolderVar: (name) => __s.vars.folder[name],
  getCollectionVar: (name) => __s.vars.collection[name],
  getOauth2CredentialVar: (name) => __s.vars.oauth2[name],

  setNextRequest: (name) => {
    __s.nextRequest = name === null || name === undefined ? null : String(name);
    __s.nextRequestSet = true;
  },
  runner: {
    setNextRequest: (name) => globalThis.bru.setNextRequest(name),
    skipRequest: () => {
      __s.skip = true;
    },
    stopExecution: () => {
      __s.stop = true;
    },
  },

  sleep: (ms) => {
    __call('sleep', { ms: Math.max(0, Number(ms) || 0) });
    return Promise.resolve();
  },

  sendRequest: (options, callback) => {
    const run = () => {
      const o = typeof options === 'string' ? { url: options } : options || {};
      let data = o.data !== undefined ? o.data : o.body;
      const r = __call('send', {
        method: String(o.method || 'GET').toUpperCase(),
        url: String(o.url || ''),
        headers: o.headers || {},
        data: data === undefined ? null : typeof data === 'string' ? data : JSON.stringify(data),
        json: data !== undefined && typeof data !== 'string',
        timeout: Number(o.timeout) || 0,
      });
      return __outResponse(r);
    };
    if (typeof callback === 'function') {
      try {
        const r = run();
        return Promise.resolve(callback(null, r));
      } catch (e) {
        return Promise.resolve(callback(e, null));
      }
    }
    try {
      return Promise.resolve(run());
    } catch (e) {
      return Promise.reject(e);
    }
  },

  runRequest: (path) => {
    try {
      return Promise.resolve(__outResponse(__call('run', { path: String(path) })));
    } catch (e) {
      return Promise.reject(e);
    }
  },

  cookies: {
    jar: () => ({
      getCookie: (url, name, cb) => __cb(cb, () => __call('cookie.get', { url, name })),
      getCookies: (url, cb) => __cb(cb, () => __call('cookie.list', { url })),
      setCookie: (url, name, value, cb) => {
        const cookie = typeof name === 'object' ? name : { key: name, value };
        return __cb(typeof name === 'object' ? value : cb, () => __call('cookie.set', { url, cookie }));
      },
      setCookies: (url, cookies, cb) =>
        __cb(cb, () => (cookies || []).forEach((cookie) => __call('cookie.set', { url, cookie }))),
      deleteCookie: (url, name, cb) => __cb(cb, () => __call('cookie.delete', { url, name })),
      deleteCookies: (url, cb) => __cb(cb, () => __call('cookie.delete', { url, name: null })),
      clear: (cb) => __cb(cb, () => __call('cookie.clear', {})),
    }),
  },

  getTestResults: () => __s.tests.map((t) => ({ ...t })),
  getAssertionResults: () => __s.assertions.map((a) => ({ ...a })),
};

const __cb = (cb, fn) => {
  let result, error = null;
  try {
    result = fn();
  } catch (e) {
    error = e;
  }
  if (typeof cb === 'function') {
    cb(error, result);
    return undefined;
  }
  if (error) return Promise.reject(error);
  return Promise.resolve(result);
};

// ------------------------------------------------------------------ expect (a subset of chai)

class AssertionError extends Error {
  constructor(message) {
    super(message);
    this.name = 'AssertionError';
  }
}
globalThis.AssertionError = AssertionError;

const __type = (v) => {
  if (v === null) return 'null';
  if (Array.isArray(v)) return 'array';
  if (v instanceof RegExp) return 'regexp';
  if (v instanceof Date) return 'date';
  if (v instanceof Error) return 'error';
  return typeof v;
};

const __deq = (a, b) => {
  if (a === b) return true;
  if (typeof a === 'number' && typeof b === 'number' && isNaN(a) && isNaN(b)) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  return ka.every((k) => __hasOwn(b, k) && __deq(a[k], b[k]));
};

const __sizeOf = (v) => {
  if (v === null || v === undefined) return undefined;
  if (typeof v === 'string' || Array.isArray(v)) return v.length;
  if (v instanceof Map || v instanceof Set) return v.size;
  if (typeof v === 'object') return Object.keys(v).length;
  return undefined;
};

const __includes = (hay, needle, deep) => {
  if (typeof hay === 'string') return hay.includes(String(needle));
  if (Array.isArray(hay)) return hay.some((x) => (deep ? __deq(x, needle) : x === needle));
  if (hay instanceof Set) return hay.has(needle);
  if (hay && typeof hay === 'object' && needle && typeof needle === 'object') {
    return Object.keys(needle).every((k) => (deep ? __deq(hay[k], needle[k]) : hay[k] === needle[k]));
  }
  return false;
};

class Assertion {
  constructor(value, message) {
    this._v = value;
    this._m = message;
    this._not = false;
    this._deep = false;
    this._nested = false;
    this._any = false;
    this._len = false;
  }

  _ok(cond, text, textNot) {
    const pass = this._not ? !cond : !!cond;
    if (!pass) {
      throw new AssertionError((this._m ? this._m + ': ' : '') + (this._not ? textNot : text));
    }
    return this;
  }

  // The value checked: its length after `.length` / `.lengthOf` used as a chain.
  get _t() {
    return this._len ? __sizeOf(this._v) : this._v;
  }

  get to() { return this; }
  get be() { return this; }
  get been() { return this; }
  get is() { return this; }
  get that() { return this; }
  get which() { return this; }
  get and() { return this; }
  get has() { return this; }
  get have() { return this; }
  get with() { return this; }
  get at() { return this; }
  get of() { return this; }
  get same() { return this; }
  get but() { return this; }
  get does() { return this; }
  get still() { return this; }
  get also() { return this; }
  get itself() { return this; }
  get not() { this._not = !this._not; return this; }
  get deep() { this._deep = true; return this; }
  get nested() { this._nested = true; return this; }
  get own() { return this; }
  get ordered() { return this; }
  get any() { this._any = true; return this; }
  get all() { this._any = false; return this; }

  get ok() { return this._ok(this._v, `expected ${__show(this._v)} to be truthy`, `expected ${__show(this._v)} to be falsy`); }
  get true() { return this._ok(this._v === true, `expected ${__show(this._v)} to be true`, `expected ${__show(this._v)} not to be true`); }
  get false() { return this._ok(this._v === false, `expected ${__show(this._v)} to be false`, `expected ${__show(this._v)} not to be false`); }
  get null() { return this._ok(this._v === null, `expected ${__show(this._v)} to be null`, `expected ${__show(this._v)} not to be null`); }
  get undefined() { return this._ok(this._v === undefined, `expected ${__show(this._v)} to be undefined`, `expected ${__show(this._v)} not to be undefined`); }
  get NaN() { return this._ok(typeof this._v === 'number' && isNaN(this._v), `expected ${__show(this._v)} to be NaN`, `expected ${__show(this._v)} not to be NaN`); }
  get finite() { return this._ok(Number.isFinite(this._v), `expected ${__show(this._v)} to be a finite number`, `expected ${__show(this._v)} not to be a finite number`); }
  get exist() { return this._ok(this._v !== null && this._v !== undefined, `expected ${__show(this._v)} to exist`, `expected ${__show(this._v)} not to exist`); }
  get exists() { return this.exist; }
  get empty() {
    const n = __sizeOf(this._v);
    return this._ok(n === 0, `expected ${__show(this._v)} to be empty`, `expected ${__show(this._v)} not to be empty`);
  }

  get length() {
    const self = this;
    self._len = true;
    const f = (n, message) => self.lengthOf(n, message);
    for (const k of ['above', 'below', 'least', 'most', 'within', 'gt', 'gte', 'lt', 'lte', 'equal', 'eq', 'greaterThan', 'lessThan']) {
      f[k] = (...a) => self[k](...a);
    }
    Object.defineProperty(f, 'not', { get: () => { self._not = !self._not; return f; } });
    return f;
  }

  lengthOf(n, message) {
    if (message) this._m = message;
    const size = __sizeOf(this._v);
    return this._ok(size === n, `expected ${__show(this._v)} to have a length of ${n} but got ${size}`, `expected ${__show(this._v)} not to have a length of ${n}`);
  }

  equal(expected, message) {
    if (message) this._m = message;
    const v = this._t;
    const same = this._deep ? __deq(v, expected) : v === expected;
    return this._ok(same, `expected ${__show(v)} to ${this._deep ? 'deeply ' : ''}equal ${__show(expected)}`, `expected ${__show(v)} not to ${this._deep ? 'deeply ' : ''}equal ${__show(expected)}`);
  }
  equals(e, m) { return this.equal(e, m); }
  eq(e, m) { return this.equal(e, m); }
  eql(expected, message) {
    this._deep = true;
    return this.equal(expected, message);
  }
  eqls(e, m) { return this.eql(e, m); }

  above(n, message) {
    if (message) this._m = message;
    return this._ok(this._t > n, `expected ${__show(this._t)} to be above ${__show(n)}`, `expected ${__show(this._t)} to be at most ${__show(n)}`);
  }
  gt(n, m) { return this.above(n, m); }
  greaterThan(n, m) { return this.above(n, m); }
  least(n, message) {
    if (message) this._m = message;
    return this._ok(this._t >= n, `expected ${__show(this._t)} to be at least ${__show(n)}`, `expected ${__show(this._t)} to be below ${__show(n)}`);
  }
  gte(n, m) { return this.least(n, m); }
  greaterThanOrEqual(n, m) { return this.least(n, m); }
  below(n, message) {
    if (message) this._m = message;
    return this._ok(this._t < n, `expected ${__show(this._t)} to be below ${__show(n)}`, `expected ${__show(this._t)} to be at least ${__show(n)}`);
  }
  lt(n, m) { return this.below(n, m); }
  lessThan(n, m) { return this.below(n, m); }
  most(n, message) {
    if (message) this._m = message;
    return this._ok(this._t <= n, `expected ${__show(this._t)} to be at most ${__show(n)}`, `expected ${__show(this._t)} to be above ${__show(n)}`);
  }
  lte(n, m) { return this.most(n, m); }
  lessThanOrEqual(n, m) { return this.most(n, m); }
  within(lo, hi, message) {
    if (message) this._m = message;
    const v = this._t;
    return this._ok(v >= lo && v <= hi, `expected ${__show(v)} to be within ${lo}..${hi}`, `expected ${__show(v)} not to be within ${lo}..${hi}`);
  }
  closeTo(expected, delta, message) {
    if (message) this._m = message;
    return this._ok(Math.abs(this._v - expected) <= delta, `expected ${__show(this._v)} to be close to ${expected} ±${delta}`, `expected ${__show(this._v)} not to be close to ${expected} ±${delta}`);
  }
  approximately(e, d, m) { return this.closeTo(e, d, m); }

  a(type, message) {
    if (message) this._m = message;
    const t = String(type).toLowerCase();
    const actual = __type(this._v);
    return this._ok(actual === t, `expected ${__show(this._v)} to be a${/^[aeiou]/.test(t) ? 'n' : ''} ${t}`, `expected ${__show(this._v)} not to be a${/^[aeiou]/.test(t) ? 'n' : ''} ${t}`);
  }
  an(t, m) { return this.a(t, m); }
  instanceOf(ctor, message) {
    if (message) this._m = message;
    return this._ok(this._v instanceof ctor, `expected ${__show(this._v)} to be an instance of ${ctor && ctor.name}`, `expected ${__show(this._v)} not to be an instance of ${ctor && ctor.name}`);
  }
  instanceof(c, m) { return this.instanceOf(c, m); }

  include(needle, message) {
    if (message) this._m = message;
    return this._ok(__includes(this._v, needle, this._deep), `expected ${__show(this._v)} to include ${__show(needle)}`, `expected ${__show(this._v)} not to include ${__show(needle)}`);
  }
  includes(n, m) { return this.include(n, m); }
  contain(n, m) { return this.include(n, m); }
  contains(n, m) { return this.include(n, m); }
  string(needle, message) {
    if (message) this._m = message;
    return this._ok(typeof this._v === 'string' && this._v.includes(needle), `expected ${__show(this._v)} to contain ${__show(needle)}`, `expected ${__show(this._v)} not to contain ${__show(needle)}`);
  }
  match(re, message) {
    if (message) this._m = message;
    const r = re instanceof RegExp ? re : new RegExp(re);
    return this._ok(r.test(String(this._v)), `expected ${__show(this._v)} to match ${r}`, `expected ${__show(this._v)} not to match ${r}`);
  }
  matches(re, m) { return this.match(re, m); }
  oneOf(list, message) {
    if (message) this._m = message;
    const found = (list || []).some((x) => (this._deep ? __deq(x, this._v) : x === this._v));
    return this._ok(found, `expected ${__show(this._v)} to be one of ${__show(list)}`, `expected ${__show(this._v)} not to be one of ${__show(list)}`);
  }
  members(list, message) {
    if (message) this._m = message;
    const v = Array.isArray(this._v) ? this._v : [];
    const has = (x) => v.some((y) => (this._deep ? __deq(x, y) : x === y));
    const ok = list.length === v.length && list.every(has);
    return this._ok(ok, `expected ${__show(this._v)} to have the members ${__show(list)}`, `expected ${__show(this._v)} not to have the members ${__show(list)}`);
  }
  keys(...args) {
    const wanted = args.length === 1 && Array.isArray(args[0]) ? args[0] : args.length === 1 && args[0] && typeof args[0] === 'object' ? Object.keys(args[0]) : args;
    const actual = this._v && typeof this._v === 'object' ? Object.keys(this._v) : [];
    const ok = this._any ? wanted.some((k) => actual.includes(k)) : wanted.every((k) => actual.includes(k));
    return this._ok(ok, `expected ${__show(this._v)} to have ${this._any ? 'any of the' : 'the'} keys ${__show(wanted)}`, `expected ${__show(this._v)} not to have the keys ${__show(wanted)}`);
  }
  key(...a) { return this.keys(...a); }
  property(name, ...rest) {
    const message = rest.length > 1 ? rest[1] : undefined;
    if (message) this._m = message;
    let has, value;
    if (this._nested) {
      value = __path(this._v, name);
      has = value !== undefined;
    } else {
      has = this._v !== null && this._v !== undefined && name in Object(this._v);
      value = has ? this._v[name] : undefined;
    }
    if (rest.length === 0) {
      this._ok(has, `expected ${__show(this._v)} to have the property ${__show(name)}`, `expected ${__show(this._v)} not to have the property ${__show(name)}`);
    } else {
      const expected = rest[0];
      const same = has && (this._deep ? __deq(value, expected) : value === expected);
      this._ok(same, `expected ${__show(this._v)} to have the property ${__show(name)} of ${__show(expected)}, but got ${__show(value)}`, `expected ${__show(this._v)} not to have the property ${__show(name)} of ${__show(expected)}`);
    }
    if (!this._not) this._v = value;
    return this;
  }
  ownProperty(n, ...r) { return this.property(n, ...r); }
  haveOwnProperty(n, ...r) { return this.property(n, ...r); }
  satisfy(fn, message) {
    if (message) this._m = message;
    return this._ok(fn(this._v), `expected ${__show(this._v)} to satisfy the function`, `expected ${__show(this._v)} not to satisfy the function`);
  }
  satisfies(fn, m) { return this.satisfy(fn, m); }
  throw(expected) {
    let thrown = null;
    try {
      this._v();
    } catch (e) {
      thrown = e;
    }
    let ok = thrown !== null;
    if (ok && expected !== undefined) {
      if (typeof expected === 'string') ok = __err(thrown).includes(expected);
      else if (expected instanceof RegExp) ok = expected.test(__err(thrown));
      else if (typeof expected === 'function') ok = thrown instanceof expected;
    }
    return this._ok(ok, `expected the function to throw${expected !== undefined ? ' ' + __show(String(expected)) : ''}`, `expected the function not to throw, but it threw ${__show(__err(thrown))}`);
  }
  throws(e) { return this.throw(e); }
}

globalThis.expect = (value, message) => new Assertion(value, message);
globalThis.expect.fail = (message) => {
  throw new AssertionError(message || 'expect.fail()');
};

const __assert = (cond, message) => {
  if (!cond) throw new AssertionError(message || 'assertion failed');
};
Object.assign(__assert, {
  ok: (v, m) => __assert(v, m || `expected ${__show(v)} to be truthy`),
  isOk: (v, m) => __assert(v, m || `expected ${__show(v)} to be truthy`),
  notOk: (v, m) => __assert(!v, m || `expected ${__show(v)} to be falsy`),
  isTrue: (v, m) => __assert(v === true, m || `expected ${__show(v)} to be true`),
  isFalse: (v, m) => __assert(v === false, m || `expected ${__show(v)} to be false`),
  isNull: (v, m) => __assert(v === null, m || `expected ${__show(v)} to be null`),
  isNotNull: (v, m) => __assert(v !== null, m || `expected ${__show(v)} not to be null`),
  isDefined: (v, m) => __assert(v !== undefined, m || 'expected a defined value'),
  isUndefined: (v, m) => __assert(v === undefined, m || `expected ${__show(v)} to be undefined`),
  equal: (a, b, m) => __assert(a == b, m || `expected ${__show(a)} to equal ${__show(b)}`),
  notEqual: (a, b, m) => __assert(a != b, m || `expected ${__show(a)} not to equal ${__show(b)}`),
  strictEqual: (a, b, m) => __assert(a === b, m || `expected ${__show(a)} to equal ${__show(b)}`),
  notStrictEqual: (a, b, m) => __assert(a !== b, m || `expected ${__show(a)} not to equal ${__show(b)}`),
  deepEqual: (a, b, m) => __assert(__deq(a, b), m || `expected ${__show(a)} to deeply equal ${__show(b)}`),
  notDeepEqual: (a, b, m) => __assert(!__deq(a, b), m || `expected ${__show(a)} not to deeply equal ${__show(b)}`),
  include: (h, n, m) => __assert(__includes(h, n, false), m || `expected ${__show(h)} to include ${__show(n)}`),
  match: (v, re, m) => __assert(re.test(String(v)), m || `expected ${__show(v)} to match ${re}`),
  lengthOf: (v, n, m) => __assert(__sizeOf(v) === n, m || `expected ${__show(v)} to have a length of ${n}`),
  typeOf: (v, t, m) => __assert(__type(v) === t, m || `expected ${__show(v)} to be a ${t}`),
  isArray: (v, m) => __assert(Array.isArray(v), m || `expected ${__show(v)} to be an array`),
  isString: (v, m) => __assert(typeof v === 'string', m || `expected ${__show(v)} to be a string`),
  isNumber: (v, m) => __assert(typeof v === 'number', m || `expected ${__show(v)} to be a number`),
  isObject: (v, m) => __assert(__type(v) === 'object', m || `expected ${__show(v)} to be an object`),
  fail: (m) => __assert(false, m || 'assert.fail()'),
});
globalThis.assert = __assert;

// ------------------------------------------------------------------ test()

globalThis.test = (name, fn) => {
  const record = { name: String(name), passed: true, error: null };
  __s.tests.push(record);
  try {
    const r = fn();
    if (r && typeof r.then === 'function') {
      __pending.push(
        r.then(
          () => {},
          (e) => {
            record.passed = false;
            record.error = __err(e);
          },
        ),
      );
    }
  } catch (e) {
    record.passed = false;
    record.error = __err(e);
  }
};

// ------------------------------------------------------------------ assertions and response variables

const __expr = (expression) => {
  const text = String(expression).trim();
  // `res.body.a.b`, `res.status`, `res('a.b')` and other expressions over req, res and bru.
  return new Function('res', 'req', 'bru', `return (${text});`)(globalThis.res, globalThis.req, globalThis.bru);
};

const __rhs = (raw, operator) => {
  const text = __interpolate(raw === undefined || raw === null ? '' : String(raw)).trim();
  const one = (t) => {
    t = t.trim();
    if (/^".*"$/s.test(t) || /^'.*'$/s.test(t)) return t.slice(1, -1);
    if (t === 'true') return true;
    if (t === 'false') return false;
    if (t === 'null') return null;
    if (t === 'undefined') return undefined;
    if (t !== '' && !isNaN(Number(t))) return Number(t);
    if ((t.startsWith('{') && t.endsWith('}')) || (t.startsWith('[') && t.endsWith(']'))) {
      try {
        return JSON.parse(t);
      } catch (e) {}
    }
    return t;
  };
  if (operator === 'in' || operator === 'notIn' || operator === 'between') {
    if (text.startsWith('[')) {
      try {
        return JSON.parse(text);
      } catch (e) {}
    }
    return text.split(',').map(one);
  }
  if (operator === 'matches' || operator === 'notMatches') {
    const m = /^\/(.*)\/([a-z]*)$/s.exec(text);
    return m ? new RegExp(m[1], m[2]) : new RegExp(text);
  }
  return one(text);
};

const __checks = {
  eq: (a, b) => expect(a).to.deep.equal(b),
  neq: (a, b) => expect(a).not.to.deep.equal(b),
  gt: (a, b) => expect(a).to.be.above(b),
  gte: (a, b) => expect(a).to.be.at.least(b),
  lt: (a, b) => expect(a).to.be.below(b),
  lte: (a, b) => expect(a).to.be.at.most(b),
  in: (a, b) => expect(a).to.be.deep.oneOf(b),
  notIn: (a, b) => expect(a).not.to.be.deep.oneOf(b),
  contains: (a, b) => expect(a).to.deep.include(b),
  notContains: (a, b) => expect(a).not.to.deep.include(b),
  length: (a, b) => expect(a).to.have.lengthOf(b),
  matches: (a, b) => expect(a).to.match(b),
  notMatches: (a, b) => expect(a).not.to.match(b),
  startsWith: (a, b) => expect(String(a).startsWith(String(b)), `expected ${__show(a)} to start with ${__show(b)}`).to.be.true,
  endsWith: (a, b) => expect(String(a).endsWith(String(b)), `expected ${__show(a)} to end with ${__show(b)}`).to.be.true,
  between: (a, b) => expect(a).to.be.within(b[0], b[1]),
  isEmpty: (a) => expect(a).to.be.empty,
  isNotEmpty: (a) => expect(a).not.to.be.empty,
  isNull: (a) => expect(a).to.be.null,
  isUndefined: (a) => expect(a).to.be.undefined,
  isDefined: (a) => expect(a).to.exist,
  isTruthy: (a) => expect(a).to.be.ok,
  isFalsy: (a) => expect(a).not.to.be.ok,
  isJson: (a) => expect(__type(a) === 'object' || __type(a) === 'array', `expected ${__show(a)} to be JSON`).to.be.true,
  isNumber: (a) => expect(a).to.be.a('number'),
  isString: (a) => expect(a).to.be.a('string'),
  isBoolean: (a) => expect(a).to.be.a('boolean'),
  isArray: (a) => expect(a).to.be.an('array'),
};

const __runAssertions = (list) => {
  for (const a of list) {
    const record = { expression: a.expression, operator: a.operator, value: a.value, passed: true, error: null, actual: null };
    try {
      const check = __checks[a.operator];
      if (!check) throw new Error(`unknown operator "${a.operator}"`);
      const actual = __expr(a.expression);
      record.actual = __show(actual);
      check(actual, __rhs(a.value, a.operator));
    } catch (e) {
      record.passed = false;
      record.error = __err(e);
    }
    __s.assertions.push(record);
  }
};

const __runResponseVars = (list) => {
  for (const v of list) {
    try {
      const value = __expr(v.expression);
      if (v.scope === 'environment') globalThis.bru.setEnvVar(v.name, value);
      else if (v.scope === 'global') globalThis.bru.setGlobalEnvVar(v.name, value);
      else globalThis.bru.setVar(v.name, value);
    } catch (e) {
      __s.errors.push({ label: `response variable ${v.name}`, error: __err(e) });
    }
  }
};

// ------------------------------------------------------------------ running

const __AsyncFunction = (async () => {}).constructor;

// Runs the blocks one by one; with `stopOnError`, the first error stops the rest.
const __runBlocks = async (blocks, stopOnError) => {
  for (const [label, code] of blocks) {
    try {
      const fn = new __AsyncFunction('req', 'res', 'bru', 'test', 'expect', code);
      await fn(globalThis.req, globalThis.res, globalThis.bru, globalThis.test, globalThis.expect);
    } catch (e) {
      __s.errors.push({ label, error: __err(e) });
      if (stopOnError) return false;
    }
  }
  return true;
};

const __main = async (program) => {
  try {
    if (program.responseVars.length) __runResponseVars(program.responseVars);
    const ok = await __runBlocks(program.scripts, program.stopOnError);
    if (ok || !program.stopOnError) {
      if (program.assertions.length) __runAssertions(program.assertions);
      await __runBlocks(program.tests, false);
      await Promise.all(__pending);
    }
  } catch (e) {
    __s.errors.push({ label: 'script', error: __err(e) });
  }
  __s.done = true;
};
