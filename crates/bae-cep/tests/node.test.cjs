// Run with node --test crates/bae-cep/tests/node.test.cjs. The JS here is
// the code injected into a WebView, with a mock WebView transport.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function page(platform, root, web = {}) {
  const p = platform === "win32" ? path.win32 : path.posix;
  const pageFolder = p.join(root, "listener");
  const chunk = p.join(root, "assets", "shared.cjs");
  class Request {
    open(method, url) {
      this.url = url;
    }
    send(body) {
      const args = JSON.parse(body);
      let result = { err: 3 };
      if (this.url.endsWith("/util/env")) result = { err: 0, data: {} };
      if (this.url.endsWith("/util/zlib")) {
        const zlib = require("node:zlib");
        result = { data: zlib[args.op + "Sync"](Buffer.from(args.data, "base64")).toString("base64") };
      }
      if (this.url.endsWith("/net/lookup")) result = { data: [{ address: "127.0.0.1", family: 4 }] };
      if (args.path === chunk) {
        if (this.url.endsWith("/fs/stat")) result = { err: 0, data: { isFile: true } };
        if (this.url.endsWith("/fs/readFile")) {
          result = { err: 0, data: 'require("cluster"); require("node:net"); module.exports = require("constants").R_OK;' };
        }
      }
      this.status = 200;
      this.responseText = JSON.stringify(result);
    }
  }
  const ctx = {
    BAE_CONSTANTS: { platform, cwd: root, extensionFolder: root, pageFolder, pageFile: p.join(pageFolder, "index.html") },
    XMLHttpRequest: Request, setTimeout, clearTimeout, setInterval, clearInterval,
    TextEncoder, TextDecoder, URL, URLSearchParams, queueMicrotask, performance, btoa, atob, AbortController, ...web,
  };
  ctx.window = ctx;
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../src/node.js"), "utf8"), ctx);
  return ctx.require;
}

for (const [platform, root] of [["win32", "C:\\测试\\CEP"], ["darwin", "/测试/CEP"]]) {
  test(platform + " loads bundled relative modules and distinguishes missing APIs from missing files", () => {
    const load = page(platform, root);
    assert.equal(load("../assets/shared.cjs"), 4);
    assert.equal(load("node:cluster"), load("cluster"));
    assert.equal(load("net").createServer().listening, false);
    assert.equal(load("cluster").isPrimary, true);
    assert.equal(load("cluster").worker, undefined);
    assert.equal(load("constants").O_CREAT, platform === "win32" ? 256 : 512);
    assert.throws(() => load("../assets/missing.cjs"), { code: "MODULE_NOT_FOUND" });
    const Stream = load("stream").Stream;
    const from = new Stream(), to = new Stream();
    const writes = [];
    to.write = (chunk) => writes.push(chunk);
    to.end = () => writes.push(null);
    from.pipe(to);
    from.emit("data", "ok");
    from.emit("end");
    from.emit("data", "late");
    assert.deepEqual(writes, ["ok", null]);
  });
}

test("import checks are inert and unsupported operations fail at call time", async () => {
  const load = page("win32", "C:\\CEP");
  for (const [name, method] of [["dgram", "createSocket"], ["cluster", "fork"], ["https", "createServer"],
                                ["worker_threads", "Worker"], ["vm", "runInNewContext"]]) {
    const mod = load(name);
    assert.equal(await Promise.resolve(mod), mod);
    assert.equal(load("node:" + name), mod);
    for (const key of ["__esModule", "default", "then", "toJSON", Symbol.iterator, Symbol.toStringTag]) {
      assert.equal(mod[key], undefined);
    }
    const detached = mod[method];
    assert.equal(typeof detached, "function");
    assert.equal(detached, mod[method]);
    assert.throws(detached, { code: "ERR_METHOD_NOT_IMPLEMENTED" });
    assert.throws(() => new detached(), { code: "ERR_METHOD_NOT_IMPLEMENTED" });
  }
  assert.equal(JSON.stringify(load("dgram")), "{}");
  assert.equal(load("worker_threads").isMainThread, true);
  assert.equal(load("tty").isatty(1), false);
  assert.equal(load("vm").runInThisContext("20 + 22"), 42);
  assert.equal(load("perf_hooks").performance, performance);
  assert.ok(load("module").builtinModules.includes("v8"));
});

test("streams decode UTF-8 across input boundaries and split CRLF once", async () => {
  const load = page("win32", "C:\\CEP");
  const { PassThrough, Readable } = load("stream");
  const input = new PassThrough();
  const lines = load("readline").createInterface({ input });
  const seen = [];
  lines.on("line", line => seen.push(line));
  const closed = new Promise(resolve => lines.on("close", resolve));
  const bytes = Buffer.from("文件\r\nsecond\nlast");
  Readable.from([bytes.subarray(0, 1), bytes.subarray(1, 7), bytes.subarray(7)]).pipe(input);
  await closed;
  assert.deepEqual(seen, ["文件", "second", "last"]);
});

test("zlib supports synchronous, callback and piped binary data", async () => {
  const load = page("win32", "C:\\CEP");
  const z = load("node:zlib");
  const { Readable, Writable } = load("stream");
  const bytes = load("buffer").Buffer.from([0, 1, 255]);
  assert.deepEqual(z.inflateRawSync(z.deflateRawSync(bytes)), bytes);
  const packed = await new Promise((resolve, reject) => {
    z.gzip(bytes, (error, b) => error ? reject(error) : resolve(b));
  });
  assert.deepEqual(z.gunzipSync(packed), bytes);
  const output = [];
  const sink = new Writable({ write(chunk, encoding, next) { output.push(...chunk); next(); } });
  const finished = new Promise(resolve => sink.on("finish", resolve));
  Readable.from([bytes, bytes]).pipe(z.createDeflate()).pipe(z.createInflate()).pipe(sink);
  await finished;
  assert.deepEqual(output, [...bytes, ...bytes]);
});

test("address classification, async lookup and HTTP responses", async () => {
  const load = page("darwin", "/CEP", {
    fetch: async (url, request) => {
      assert.equal(url.href, "https://example.invalid/hello");
      assert.equal(request.method, "POST");
      assert.equal(request.body.toString(), "你好");
      return { status: 201, headers: new Map([["x-test", "value"]]),
        arrayBuffer: async () => new TextEncoder().encode("ok") };
    },
  });
  const net = load("net");
  assert.deepEqual(["127.0.0.1", "::1", "1.2.3.256", "01.2.3.4", "localhost"].map(net.isIP), [4, 6, 0, 0, 0]);
  assert.equal((await load("dns").promises.lookup("localhost", { family: 4 })).address, "127.0.0.1");
  const result = await new Promise((resolve, reject) => {
    const req = load("https").request("https://example.invalid/hello", { method: "POST" }, response => {
      assert.equal(response.statusCode, 201);
      assert.equal(response.headers["x-test"], "value");
      response.setEncoding("utf8");
      response.on("data", resolve);
    });
    req.on("error", reject);
    req.write("你");
    req.end("好");
  });
  assert.equal(result, "ok");
});

test("suite listeners receive matching messages, never a callback on registration", async () => {
  const posted = [];
  function panel(id) {
    const ctx = { BAE_CONSTANTS: { extensionId: id }, setTimeout,
      document: { addEventListener() {} }, addEventListener() {}, ipc: { postMessage: text => posted.push(JSON.parse(text)) } };
    ctx.window = ctx;
    vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../src/bridge.js"), "utf8"), ctx);
    return ctx;
  }
  const sender = panel("sender").__adobe_cep__;
  const receiver = panel("receiver");
  const type = "vulcan.SuiteMessage.example";
  const params = JSON.stringify({ type });
  const owner = { received: [] };
  function receive(message) { this.received.push(message.data); }
  const api = receiver.__adobe_cep__;
  api.invokeAsync("vulcanAddMessageListener", params, receive, owner);
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.deepEqual(owner.received, []);
  function send(kind, data) {
    sender.invokeSync("vulcanDispatchMessage", JSON.stringify({ vulcanMessage: { type: kind, data } }));
    const message = posted.shift();
    assert.equal(message.op, "event");
    receiver.__bae_cep.dispatch(message.event);
  }
  send(type + "-other", "ignored");
  send(type, "one");
  send(type, "two");
  api.invokeAsync("vulcanRemoveMessageListener", params, receive, owner);
  send(type, "ignored");
  assert.deepEqual(owner.received, ["one", "two"]);
});
