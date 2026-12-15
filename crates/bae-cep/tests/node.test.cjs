// Run with node --test crates/bae-cep/tests/node.test.cjs. The JS here is
// the code injected into a WebView, with only the two fs calls it makes.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function page(platform, root) {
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
    TextEncoder, TextDecoder, URL, URLSearchParams, queueMicrotask, performance,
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
    assert.throws(() => load("net").createServer(), { code: "ERR_METHOD_NOT_IMPLEMENTED" });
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
