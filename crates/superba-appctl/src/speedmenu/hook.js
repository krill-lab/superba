// Superba page patches (the speed menu with API keys, forced composer
// predictions, the durable guard, the app's language and its browser and
// Computer Use flags with API keys): runs at the start of every document of
// the desktop app's window (Page.addScriptToEvaluateOnNewDocument), before the
// renderer bundle.
// Superba fills in the placeholders for one app build and the patch sets the
// launch wants.
//
// The renderer's Rspack runtime copies each chunk's module factories into its
// module table with a plain assignment (`table[id] = factory`). A
// non-enumerable accessor on Object.prototype for each patched id sees that
// first assignment; when the factory is one this build was planned from
// (same source length and FNV-1a hash; a module shipped in several chunks is
// minified differently in each, so there may be several), the table gets the
// matching patched copy instead, as an own accessor that keeps a patched copy
// when another chunk registers the same module again. Anything else is stored
// unchanged, as a plain assignment would. The patched copies differ from the
// originals only in calling `allow` below at the speed-tier checks (the four
// of the speed menu, and the speed remembered per model from app 26.1212 on),
// `gate` for predictions, `services` and `client` for the features that use
// the desktop services and app-server request client (predictions, the
// durable guard), `i18n` and `locale` in the provider of the app's messages
// and `statsig` where the app creates its Statsig client.
(() => {
  "use strict";
  const options = __SUPERBA_OPTIONS__;
  const prediction = __SUPERBA_PREDICTION__;
  const modules = __SUPERBA_MODULES__;
  const factories = __SUPERBA_FACTORIES__;
  if (Object.prototype.hasOwnProperty.call(globalThis, "__superbaSpeedMenu")) return;
  let href = "";
  try { href = String(globalThis.location?.href ?? ""); } catch { return; }
  if (!href.startsWith("app://-/")) return;

  const state = {
    version: 1,
    patched: {},
    mismatched: {},
    allowed: 0,
    forced: 0,
    // Superba's own composer predictions (see `predictionService`).
    predictions: { services: 0, clients: 0, original: 0, requested: 0, suggested: 0, abstained: 0, failed: 0, last: null },
    // The durable guard (see `languagesService`).
    durable: { services: 0, answered: 0, passed: 0 },
    // The app's translations and language (see `i18n`, `locale`).
    language: { forced: 0, locale: null },
    // The Statsig clients seen and the gates read as on (see `statsig`).
    statsig: { clients: 0, filled: {} },
  };
  const clients = new Map();

  // The app's Statsig client (the latest one created). Its user carries the
  // window's sign-in method (`custom.auth_method`, `apikey` for an API key),
  // the same the flags are evaluated for.
  let statsigClient = null;
  const apiKeyUser = (user) => {
    const method = user?.custom?.auth_method;
    return method === "apikey" || method === "apiKey";
  };
  const apiKeySignIn = () => {
    try { return apiKeyUser(statsigClient?.getContext?.()?.user); } catch { return false; }
  };
  // The flags read as on while the client has no values from the service.
  const fillGates = new Set(Array.isArray(options.features) ? options.features : []);
  const fillAdapter = (previous) => {
    const fill = (gate, user) => {
      if (gate == null || !fillGates.has(gate.name)) return null;
      // Only while the service sent nothing (neither now nor cached): a
      // value it sent, on or off, stands.
      if (gate.details?.reason !== "NoValues" || gate.value === true) return null;
      if (!apiKeyUser(user)) return null;
      state.statsig.filled[gate.name] = (state.statsig.filled[gate.name] ?? 0) + 1;
      // A recognized value, as the app's checks require (`:Recognized`).
      return { ...gate, value: true, details: { ...gate.details, reason: "Superba:Recognized" } };
    };
    const own = {
      getGateOverride(gate, user, opts) {
        let theirs = null;
        try { theirs = previous?.getGateOverride?.(gate, user, opts) ?? null; } catch { /* theirs failed */ }
        if (theirs != null) return theirs;
        try { return fill(gate, user); } catch { return null; }
      },
    };
    if (previous == null) return own;
    return new Proxy(previous, {
      get(t, key, receiver) {
        return key === "getGateOverride" ? own.getGateOverride : Reflect.get(t, key, receiver);
      },
    });
  };
  const api = Object.freeze({
    state,
    // Match the desktop's discovered and Codex-managed SSH host IDs.
    // Other remote kinds keep the app's own speed policy.
    allow(host, method) {
      const ssh = typeof host === "string" && /^remote-ssh-(?:discovered|codex-managed):[^:\s]+$/.test(host);
      const ok = (host === "local" || ssh) && (method === "apikey" || method === "apiKey");
      if (ok) state.allowed += 1;
      return ok;
    },
    // The Statsig gate of composer predictions reads as on. Only modules of
    // that patch set call it, and they are in the script only when the
    // setting is on.
    gate(id) {
      const ok = id === "4290031608";
      if (ok) state.forced += 1;
      return ok;
    },
    // The app's translations (the Statsig layer's `enable_i18n`) read as on
    // in an API-key session when the launch chose a language.
    i18n() {
      const ok = options.language != null && apiKeySignIn();
      if (ok) state.language.forced += 1;
      return ok;
    },
    // The language the launch chose, shown in an API-key session while the
    // app's own "App language" setting is on auto-detect (`undefined`: the
    // app picks).
    locale() {
      const locale = options.language?.locale;
      if (typeof locale !== "string" || !apiKeySignIn()) return undefined;
      state.language.locale = locale;
      return locale;
    },
    // The app's Statsig client as the app creates it: remembered for the
    // sign-in method; with the features set, an override in front of the
    // app's own (if any) reads the listed gates as on while the service has
    // sent no values for an API-key user.
    statsig(c) {
      try {
        if (c == null || typeof c.getFeatureGate !== "function") return c;
        statsigClient = c;
        state.statsig.clients += 1;
        if (fillGates.size > 0) c.overrideAdapter = fillAdapter(c.overrideAdapter);
      } catch { /* never break the app */ }
      return c;
    },
    // The renderer's app-server request client of a host (one per host; the
    // latest one that can send wins). Its message dispatcher is
    // `dispatchMessage` up to app 26.1204, `transport` from 26.1209 on.
    client(c) {
      try {
        if (c && typeof c.hostId === "string" && (c.dispatchMessage ?? c.transport) != null && typeof c.sendRequest === "function") {
          clients.set(c.hostId, c);
          state.predictions.clients = clients.size;
        }
      } catch { /* never break the app */ }
    },
    // The renderer's `appServices` as the window's start-up code stores them:
    // the same object with Superba's prediction service in front of the
    // app's `cumberbatch` (predictions) and its language service in front of
    // `lsp` (the durable guard), as the launch asks.
    services(s) {
      if (s == null || (typeof s !== "object" && typeof s !== "function")) return s;
      const swaps = new Map();
      if (options.predictions) swaps.set("cumberbatch", predictionService);
      if (options.durableGuard) swaps.set("lsp", languagesService);
      if (swaps.size === 0) return s;
      const wrapped = new Map(); // key -> [the app's service, the swap]
      try {
        const proxy = new Proxy(s, {
          get(target, key, receiver) {
            const value = Reflect.get(target, key, receiver);
            const swap = swaps.get(key);
            if (!swap || value == null) return value;
            const own = Reflect.getOwnPropertyDescriptor(target, key);
            if (own && !own.configurable && !own.writable) return value;
            const known = wrapped.get(key);
            if (known?.[0] === value) return known[1];
            const next = swap(value);
            wrapped.set(key, [value, next]);
            return next;
          },
        });
        if (options.predictions) state.predictions.services += 1;
        if (options.durableGuard) state.durable.services += 1;
        return proxy;
      } catch {
        return s;
      }
    },
  });
  Object.defineProperty(globalThis, "__superbaSpeedMenu", { value: api });

  // Composer predictions without the app's main process. The app asks its
  // main process for each prediction, which needs a ChatGPT sign-in, asks
  // chatgpt.com whether predictions are on for the account and then runs
  // `thread/sample` on the app-server. Superba's service asks the main
  // process first and uses its answer when there is one; otherwise, for the
  // composer's own request (`catch_up`, which only runs while the composer
  // shows predictions and the app's setting is on), it sends `thread/sample`
  // itself through the window's app-server client, with the prompt chatgpt.com
  // serves (`prediction`) and its effort, as the main process sends them, and
  // returns what the main process would have. Local host only (remote hosts
  // keep the app's own handling). One request per turn; a newer turn of the
  // same thread, a turn that starts in it or the deadline cancels it.
  const SCHEMA = '{"type":"object","properties":{"suggestion":{"anyOf":[{"type":"string"},{"type":"null"}]}},"required":["suggestion"],"additionalProperties":false}';
  const PROMPT = `${prediction.prompt}\n\nReturn only JSON matching this schema: ${SCHEMA}.`;
  const SAMPLE_TIMEOUT_MS = 45000;
  // The prompt asks for one line of at most 240 characters.
  const MAX_SUGGESTION = 240;
  const sampled = new Map(); // [host, thread, turn] -> {promise, cancel}
  const latestOfThread = new Map(); // [host, thread] -> key of its newest turn

  const fail = (why) => {
    state.predictions.failed += 1;
    state.predictions.last = String(why).slice(0, 200);
    return null;
  };
  // The suggestion of a sample's reply text (`{"suggestion": ...}`, possibly
  // in a code fence), `undefined` when it is not one.
  const suggestionOf = (text) => {
    if (typeof text !== "string") return undefined;
    const body = text.trim().replace(/^```(?:json)?\s*/i, "").replace(/\s*```$/, "");
    for (const candidate of [body, body.slice(body.indexOf("{"), body.lastIndexOf("}") + 1)]) {
      try {
        const v = JSON.parse(candidate);
        if (v && typeof v === "object" && "suggestion" in v) {
          const line = typeof v.suggestion === "string" ? v.suggestion.replace(/\s+/g, " ").trim() : "";
          return line && line.length <= MAX_SUGGESTION ? line : null;
        }
      } catch { /* try the next form */ }
    }
    return undefined;
  };
  const requestIds = (c) => {
    try { return new Set(c.requestPromises?.keys?.() ?? []); } catch { return new Set(); }
  };

  // A turn that starts in a thread makes its pending sample useless.
  try {
    globalThis.addEventListener?.("message", (event) => {
      const m = event?.data;
      if (m?.type !== "mcp-notification" || m.method !== "turn/started") return;
      const thread = m.params?.threadId ?? m.params?.turn?.threadId;
      if (typeof thread !== "string") return;
      const key = latestOfThread.get(JSON.stringify([m.hostId ?? "local", thread]));
      if (key) sampled.get(key)?.cancel();
    });
  } catch { /* the deadline still ends it */ }

  const samplePrediction = (target) => {
    const key = JSON.stringify([target.hostId, target.threadId, target.latestTurnId]);
    const known = sampled.get(key);
    if (known) return known.promise;
    const c = clients.get(target.hostId);
    if (!c) return Promise.resolve(fail("no app-server client for host " + target.hostId));
    const thread = JSON.stringify([target.hostId, target.threadId]);
    const older = latestOfThread.get(thread);
    if (older && older !== key) sampled.get(older)?.cancel();
    latestOfThread.set(thread, key);
    const entry = { cancel() {} };
    entry.promise = (async () => {
      const requestedAt = new Date().toISOString();
      const started = performance.now();
      state.predictions.requested += 1;
      const before = requestIds(c);
      let id = null;
      try {
        const pending = c.sendRequest("thread/sample", {
          threadId: target.threadId,
          expectedTurnId: target.latestTurnId,
          prompt: PROMPT,
          effort: prediction.effort,
          threadSource: "composer_predictions",
          turnTrigger: "composer_predictions",
          responsesapiClientMetadata: {
            prediction_source_thread_id: target.threadId,
            prediction_source_turn_id: target.latestTurnId,
            prediction_trigger: target.generationTrigger,
          },
          disableMcp: true,
        }, { priority: "background", timeoutMs: SAMPLE_TIMEOUT_MS + 5000 });
        pending.catch(() => {});
        // The request is queued synchronously: its id is the new one.
        try {
          for (const [k, v] of c.requestPromises ?? []) if (!before.has(k) && v?.method === "thread/sample") id = k;
        } catch { /* no cancel then */ }
        let stop;
        const stopped = new Promise((resolve) => { stop = resolve; });
        entry.cancel = () => {
          if (id != null) c.sendRequest("thread/sample/cancel", { requestId: id }, { priority: "background" }).catch(() => {});
          id = null;
          stop("cancelled");
        };
        const timer = setTimeout(() => entry.cancel(), SAMPLE_TIMEOUT_MS);
        let response;
        try {
          response = await Promise.race([pending, stopped.then((why) => { throw new Error(why); })]);
        } finally {
          clearTimeout(timer);
        }
        id = null;
        const result = response?.result ?? response;
        if (result?.sourceTurnId != null && result.sourceTurnId !== target.latestTurnId) return fail("sampled another turn");
        const text = suggestionOf(result?.text);
        if (text === undefined) return fail("no suggestion in the reply");
        if (text == null) state.predictions.abstained += 1;
        else state.predictions.suggested += 1;
        state.predictions.last = text;
        const number = (v) => (v == null ? undefined : Number(v));
        // What the app's main process returns (the composer, its accept
        // handling and the app's telemetry read these).
        return {
          requestedAt,
          hostKind: "local",
          text,
          responseId: result?.responseId ?? `superba-${key}`,
          generationTrigger: target.generationTrigger,
          sourceTurnId: target.latestTurnId,
          model: null,
          reasoningEffort: prediction.effort,
          serviceTier: null,
          parentReasoningEffort: null,
          configuredReasoningEffort: prediction.effort,
          promptVersion: prediction.promptVersion,
          totalDurationMs: Math.round(performance.now() - started),
          inputTokens: number(result?.inputTokens),
          cachedInputTokens: number(result?.cachedInputTokens),
        };
      } catch (e) {
        sampled.delete(key);
        return fail(e?.message ?? e);
      }
    })();
    sampled.set(key, entry);
    for (const k of sampled.keys()) {
      if (sampled.size <= 32) break;
      sampled.delete(k);
    }
    return entry.promise;
  };

  // The durable guard (app 26.1123 and earlier, see `plan.rs`). The renderer
  // asks the main process for the languages configured on each host again
  // whenever the host's connection state changes. For the cloud host
  // `durable` the main process opens the connection to answer. In an
  // API-key session that fails at once ("Sign in to ChatGPT to start a
  // durable thread.") and changes the state again, thousands of times a
  // second while Settings is open. While the local host reports an API-key
  // sign-in, the hook answers for `durable` itself, as the main process
  // does for a host it does not know: no languages. Every other host, other
  // sign-ins and any doubt about the sign-in (no local client yet, the check
  // failed) keep the app's own answer. The check runs again on each call (a
  // hot switch changes the sign-in) and changes no app state.
  const DURABLE = "durable";
  const apiKeySession = async () => {
    const local = clients.get("local");
    if (!local) return false;
    try {
      const status = await local.sendRequest(
        "getAuthStatus",
        { includeToken: false, refreshToken: false },
        { priority: "critical", timeoutMs: 3000 },
      );
      return status?.authMethod === "apikey" || status?.authMethod === "apiKey";
    } catch {
      return false;
    }
  };
  const languagesService = (original) => {
    const own = {
      configuredLanguageIds(host, ...rest) {
        if (host !== DURABLE) return original.configuredLanguageIds(host, ...rest);
        return (async () => {
          if (await apiKeySession()) {
            state.durable.answered += 1;
            return [];
          }
          state.durable.passed += 1;
          return original.configuredLanguageIds(host, ...rest);
        })();
      },
    };
    return new Proxy(original, {
      get(t, key, receiver) {
        return Object.prototype.hasOwnProperty.call(own, key) ? own[key] : Reflect.get(t, key, receiver);
      },
    });
  };

  const predictionService = (original) => {
    const own = {
      async isEnabledByRemoteConfig() {
        return true;
      },
      async requestUserMessagePrediction(target, onIneligible) {
        try {
          const answer = await original.requestUserMessagePrediction(target, onIneligible);
          if (answer != null) {
            state.predictions.original += 1;
            return answer;
          }
        } catch { /* no ChatGPT sign-in, or the main process failed */ }
        if (target?.generationTrigger !== "catch_up" || target.hostId !== "local" || target.threadId == null || target.latestTurnId == null) {
          return null;
        }
        return samplePrediction(target);
      },
    };
    return new Proxy(original, {
      get(t, key, receiver) {
        return Object.prototype.hasOwnProperty.call(own, key) ? own[key] : Reflect.get(t, key, receiver);
      },
    });
  };

  const toText = Function.prototype.toString;
  const fnv = (text) => {
    let hash = 0x811c9dc5;
    for (let i = 0; i < text.length; i += 1) {
      hash ^= text.charCodeAt(i);
      hash = Math.imul(hash, 0x01000193) >>> 0;
    }
    return hash >>> 0;
  };
  const proto = Object.prototype;

  // id -> [{len, fnv, patched}]
  const variants = new Map();
  modules.forEach((m, i) => {
    const patched = factories[i]?.[m.id];
    if (typeof patched !== "function") return;
    if (!variants.has(m.id)) variants.set(m.id, []);
    variants.get(m.id).push({ len: m.len, fnv: m.fnv, patched });
  });

  for (const [id, known] of variants) {
    // The patched copy for `value`, or null when it is not a planned factory.
    const planned = (value) => {
      if (typeof value !== "function") return null;
      let text;
      try { text = toText.call(value); } catch { return null; }
      let hash = null;
      for (const v of known) {
        if (v.len !== text.length) continue;
        hash ??= fnv(text);
        if (v.fnv === hash) return v.patched;
      }
      state.mismatched[id] = text.length;
      return null;
    };
    const store = (target, value) => {
      try {
        Object.defineProperty(target, id, { value, writable: true, enumerable: true, configurable: true });
      } catch { /* a frozen object rejects it, as the assignment would */ }
    };
    Object.defineProperty(proto, id, {
      configurable: true,
      enumerable: false,
      get() { return undefined; },
      set(value) {
        const first = this === proto ? null : planned(value);
        if (!first) {
          store(this, value);
          return;
        }
        let current = first;
        state.patched[id] = (state.patched[id] ?? 0) + 1;
        try {
          Object.defineProperty(this, id, {
            configurable: true,
            enumerable: true,
            get() { return current; },
            set(next) {
              const copy = planned(next);
              if (copy) {
                state.patched[id] += 1;
                // The first patched copy stays: the module may have run already.
              } else {
                current = next;
              }
            },
          });
        } catch {
          store(this, value);
          return;
        }
        delete proto[id];
      },
    });
  }
})();
