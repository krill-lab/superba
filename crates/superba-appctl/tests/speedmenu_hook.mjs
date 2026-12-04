// Run with node --test crates/superba-appctl/tests/speedmenu_hook.mjs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { setImmediate } from "node:timers/promises";
import test from "node:test";
import { runInNewContext } from "node:vm";

const template = readFileSync(new URL("../src/speedmenu/hook.js", import.meta.url), "utf8");

function fixture(authMethods, { enabled = true, bridgeAvailable = true, disconnectFailures = 0 } = {}) {
  const reads = [];
  const remoteChanges = [];
  const services = {
    remoteConnections: bridgeAvailable ? {
      async setAutoConnect({ hostId, autoConnect }) {
        remoteChanges.push({ hostId, autoConnect });
        if (remoteChanges.length <= disconnectFailures) throw new Error("preference owner not ready");
        return { state: "disconnected" };
      },
    } : undefined,
  };
  const context = {
    location: { href: "app://-/settings/personalization" },
    setTimeout: queueMicrotask,
  };
  const script = template
    .replace("__SUPERBA_OPTIONS__", JSON.stringify({
      predictions: false,
      disconnectApiKeyDurable: enabled,
    }))
    .replace("__SUPERBA_PREDICTION__", "{}")
    .replace("__SUPERBA_MODULES__", "[]")
    .replace("__SUPERBA_FACTORIES__", "[]");
  runInNewContext(script, context);
  function client(hostId) {
    return {
      hostId,
      dispatchMessage() {},
      async sendRequest(method, { includeToken, refreshToken }) {
        const authMethod = authMethods[reads.length];
        reads.push({ hostId, method, includeToken, refreshToken });
        if (authMethod instanceof Error) throw authMethod;
        return { authMethod };
      },
    };
  }
  return { hook: context.__superbaSpeedMenu, services, client, reads, remoteChanges };
}

test("API-key startup disconnects only the durable host", async () => {
  const { hook, services, client, reads, remoteChanges } = fixture(["apikey"]);
  assert.equal(hook.services(services), services);
  hook.client(client("durable"));
  hook.client(client("ssh:fixture"));
  assert.equal(reads.length, 0);
  const local = client("local");
  hook.client(local);
  hook.client(local);
  hook.services(services);
  await setImmediate();
  assert.deepEqual(reads, [{
    hostId: "local",
    method: "getAuthStatus",
    includeToken: false,
    refreshToken: false,
  }]);
  assert.deepEqual(remoteChanges, [{ hostId: "durable", autoConnect: false }]);
});

test("startup waits for the local auth mode when the client arrives first", async () => {
  const { hook, services, client, reads, remoteChanges } = fixture([
    new Error("core starting"), null, "apiKey",
  ]);
  hook.client(client("local"));
  assert.equal(reads.length, 0);
  hook.services(services);
  await setImmediate();
  assert.equal(reads.length, 3);
  assert.deepEqual(remoteChanges, [{ hostId: "durable", autoConnect: false }]);
});

test("account sign-ins and an unavailable auth mode leave the host alone", async () => {
  for (const method of ["chatgpt", "chatgptAuthTokens", "personalAccessToken", "amazonBedrock", null]) {
    const { hook, services, client, reads, remoteChanges } = fixture([method, method, method]);
    hook.client(client("local"));
    hook.services(services);
    await setImmediate();
    assert.equal(reads.length, method === null ? 3 : 1, String(method));
    assert.deepEqual(remoteChanges, [], String(method));
  }
});

test("a failed disconnect gets bounded retries with fresh auth checks", async () => {
  const { hook, services, client, reads, remoteChanges } = fixture(
    ["apikey", "apikey", "apikey"],
    { disconnectFailures: 10 },
  );
  hook.services(services);
  const local = client("local");
  hook.client(local);
  await setImmediate();
  hook.client(local);
  hook.services(services);
  await setImmediate();
  assert.equal(reads.length, 3);
  assert.equal(remoteChanges.length, 3);
});

test("disabled or unavailable connection controls leave the services alone", async () => {
  for (const options of [{ enabled: false }, { bridgeAvailable: false }]) {
    const { hook, services, client, reads, remoteChanges } = fixture(["apikey"], options);
    hook.client(client("local"));
    assert.equal(hook.services(services), services);
    await setImmediate();
    assert.deepEqual(reads, []);
    assert.deepEqual(remoteChanges, []);
  }
});
