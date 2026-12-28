// What a page does with Node, and what comes of it: the same in After Effects and in BAE.
// Every check gives a value that does not depend on the computer; `expected.json` has
// those of After Effects 26.2 (tests/panel/README.md).
(function () {
  "use strict";
  const windows = process.platform === "win32";
  const { Buffer } = require("buffer");
  const fs = require("fs"), os = require("os"), path = require("path"), cp = require("child_process"), crypto = require("crypto");
  const events = require("events"), http = require("http"), stream = require("stream"), url = require("url"), util = require("util");
  // Made for these tests with OpenSSL, 1024 bits; it opens nothing.
  const PRIVATE = `-----BEGIN PRIVATE KEY-----
MIICdwIBADANBgkqhkiG9w0BAQEFAASCAmEwggJdAgEAAoGBAKbuwoSAz4C1URRY
cNRYTdmH9Ni32g8Wu1JrDi+RdazMcJQKeP3S1lnySEG3Wqj7jDocstclQHTjWtCu
1rPQ5tL4pHIRoEV20Msjs4ed8MfNImM3tYfGjhpLStrpCnkmmpOlZxLSsHgv+T8K
L5F3vJHOVWpxT4dVuOhwI1knBeFVAgMBAAECgYBjCdB6EHoLoIdEDNyT/vfhEVpg
oWNMBG6KjV1TN3ebV4eLLVNvNAFcR/Q6mO++xc8CQziPkFhXgPPGT5SuBkiK+Qfj
o4tvVGhLcPglWuUPuwkthH3yUPcLanFFxjGx6XayzR3OhOMAUhby/mS2uOBYqhWH
mfZ25Twyo0ZjbU+3gQJBANJz00Lpi5iOso8QmwmSpBbX5xJy8mOOrKTu8mcXkNOR
TN+AgTHV7iRL9gAh402UNiMtWBG54g40tsp62xMmOyUCQQDLD7V/73l9m3E013MI
GVUUFLq1iGHNLQo4psfDHvrzE5/ywpv8rXhhTONYxiGIWtWP9pacORTu5sHyLyGS
9s5xAkEAnfSrOwyZZv6rjG+VPgEfQbn4yEMYJJtAf2aM782jOPhUr2f/EA2WeQ2+
bOkCdwbn/00YTe2reqgcDitZ5KyMNQJAF0je3CO+v6uCaLfH5gbZnare2hAgfuGK
SYK+Z153EkaO0cyFDI1rv2SMsVJO6A7abF6vWIynHNnzJW1IIU0R0QJBAICW7Icw
LmCPSH/J6ehahPzwAQrM5fKmLCct/beMK5L1UkoW6aPEPRq30EkOrf2a92K+6YQa
wBkRrm5HFSoRoGY=
-----END PRIVATE KEY-----
`;
  const PUBLIC = `-----BEGIN PUBLIC KEY-----
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQCm7sKEgM+AtVEUWHDUWE3Zh/TY
t9oPFrtSaw4vkXWszHCUCnj90tZZ8khBt1qo+4w6HLLXJUB041rQrtaz0ObS+KRy
EaBFdtDLI7OHnfDHzSJjN7WHxo4aS0ra6Qp5JpqTpWcS0rB4L/k/Ci+Rd7yRzlVq
cU+HVbjocCNZJwXhVQIDAQAB
-----END PUBLIC KEY-----
`;
  const folder = () => fs.mkdtempSync(path.join(os.tmpdir(), "bae panel "));
  // A program that is on every computer, and prints its line as it is.
  const echo = text => (windows ? "echo " + text : "echo '" + text + "'");
  const said = error => [error.name, error.code, error.syscall].map(String).join(" ");
  const refused = run => { try { run(); return "done"; } catch (error) { return said(error); } };
  const once = (emitter, name) => new Promise(resolve => emitter.once(name, (...args) => resolve(args)));
  const read = async from => { const parts = []; for await (const part of from) parts.push(Buffer.from(part)); return Buffer.concat(parts).toString(); };
  const lines = text => String(text).replace(/\r/g, "").trim();

  const CHECKS = {
    // ---- programs
    exec: () => new Promise(resolve => cp.exec(echo("one two"), (error, out, err) => resolve([error, lines(out), err]))),
    "exec, a path and a text in quotes": () => new Promise(resolve => {
      const file = path.join(folder(), "a b.txt");
      fs.writeFileSync(file, "in the file");
      cp.exec((windows ? "type " : "cat ") + '"' + file + '"', (error, out) => resolve([error, out]));
    }),
    "exec fails": () => new Promise(resolve => cp.exec("exit 3", (error, out, err) => resolve([error.code, error.killed, error.signal, error.cmd, out, err]))),
    "exec with a folder and an environment": () => new Promise(resolve => {
      const cwd = fs.realpathSync(folder());
      // (Windows' shell writes in the letters of its own code page.)
      const env = Object.assign({}, process.env, { BAE_PANEL: windows ? "hello you" : "你好" });
      cp.exec(windows ? "cd&echo %BAE_PANEL%" : "pwd; echo $BAE_PANEL", { cwd, env }, (error, out) => resolve([error, lines(out).split("\n").map(l => l.trim()).join() === [cwd, env.BAE_PANEL].join()]));
    }),
    "exec, promised": async () => { const { stdout, stderr } = await util.promisify(cp.exec)(echo("p")); return [lines(stdout), stderr]; },
    "exec stopped after a time": () => new Promise(resolve =>
      cp.exec(windows ? "ping -n 20 127.0.0.1" : "exec sleep 20", { timeout: 300 }, error => resolve([error.killed, error.signal]))),
    execSync: () => [lines(cp.execSync(echo("sync"))), Buffer.isBuffer(cp.execSync(echo("x"))), lines(cp.execSync(echo("y"), { encoding: "utf8" }))],
    "execSync fails": () => { try { cp.execSync("exit 4", { stdio: "pipe" }); return "done"; } catch (error) { return [error.status, error.signal, error.message, Array.isArray(error.output)]; } },
    execFile: () => new Promise(resolve => {
      const [file, args] = windows ? [process.env.ComSpec, ["/c", "echo", "a"]] : ["/bin/echo", ["a", "b  c", '"q"']];
      cp.execFile(file, args, (error, out) => resolve([error, windows ? lines(out) === "a" : out === 'a b  c "q"\n']));
    }),
    "execFile, no such program": () => new Promise(resolve => cp.execFile("no-such-program-of-bae", [], error => resolve([error.code, error.syscall, error.path]))),
    spawn: async () => {
      const child = windows ? cp.spawn("findstr", ["x"]) : cp.spawn("cat"), out = read(child.stdout), seen = [];
      child.on("spawn", () => seen.push("spawn")).on("exit", (code, signal) => seen.push("exit " + code + " " + signal));
      child.stdin.write("x1\n");
      child.stdin.end("x2\n");
      const [code, signal] = await once(child, "close");
      return [lines(await out), code, signal, seen, child.exitCode, child.signalCode, child.killed, typeof child.pid, child.stdio.length];
    },
    "spawn, left alone": async () => {
      const child = cp.spawn(windows ? process.env.ComSpec : "/bin/sh", [windows ? "/c" : "-c", "exit 5"], { detached: true, stdio: "ignore" });
      child.unref();
      return [child.stdin, child.stdout, child.stderr, await once(child, "exit")];
    },
    "spawn, no such program": async () => {
      const child = cp.spawn("no-such-program-of-bae", ["a"]);
      const [error] = await once(child, "error");
      return [child.pid, said(error), error.spawnargs];
    },
    "spawn, ended": async () => {
      const child = windows ? cp.spawn("ping", ["-n", "20", "127.0.0.1"]) : cp.spawn("sleep", ["20"]);
      const runs = process.kill(child.pid, 0), killed = child.kill(), [code, signal] = await once(child, "exit");
      return [runs, killed, child.killed, [code, signal], child.kill(), refused(() => process.kill(child.pid, 0))];
    },
    spawnSync: () => {
      const ran = windows ? cp.spawnSync("findstr", ["i"], { input: "in" }) : cp.spawnSync("cat", { input: "in" });
      const missing = cp.spawnSync("no-such-program-of-bae");
      return [ran.status, ran.signal, lines(ran.stdout), String(ran.stderr), ran.output.length, missing.status, said(missing.error)];
    },
    "spawn through the shell": async () => { const child = cp.spawn(echo("s  t"), { shell: true }); return lines(await read(child.stdout)); },

    // ---- the computer
    os: () => {
      const first = Object.values(os.networkInterfaces()).flat().find(a => a.address === "127.0.0.1"), user = os.userInfo();
      return [typeof os.hostname(), os.hostname().length > 0, /^\d+\.\d+/.test(os.release()), os.version().length > 0, os.totalmem() > 1e9, os.freemem() > 0,
        os.uptime() > 1, os.loadavg().length, first, Object.keys(user).sort(), user.homedir === os.homedir(), os.cpus().length > 0, os.cpus()[0].model.length > 0,
        os.constants.signals.SIGTERM, os.constants.errno.ENOENT, os.constants.priority.PRIORITY_HIGH];
    },
    process: () => [typeof process.ppid, process.release.name, typeof process.cpuUsage().user, process.stdout.isTTY || false, process.version, process.title.length > 0,
      windows || process.getuid() === os.userInfo().uid],
    "process.chdir": () => {
      const before = process.cwd(), to = fs.realpathSync(folder());
      process.chdir(to);
      try {
        fs.writeFileSync("here.txt", "x");
        return [process.cwd() === to, path.resolve("a") === path.join(to, "a"), fs.existsSync(path.join(to, "here.txt")), refused(() => process.chdir("no-such-folder"))];
      } finally { process.chdir(before); }
    },

    // ---- files
    "owners and modes": async () => {
      const file = path.join(folder(), "f"), about = () => fs.statSync(file);
      fs.writeFileSync(file, "x");
      const { uid, gid } = about(), fd = fs.openSync(file, "r+");
      fs.chownSync(file, uid, gid);
      fs.lchownSync(file, uid, gid);
      await fs.promises.chown(file, uid, gid);
      await util.promisify(fs.chown)(file, uid, gid);
      fs.fchownSync(fd, uid, gid);
      fs.fchmodSync(fd, 0o444);
      const locked = about().mode & 0o200;
      fs.fchmodSync(fd, 0o644);
      fs.futimesSync(fd, 100, 200);
      const time = about().mtimeMs;
      fs.lutimesSync(file, 100, 300);
      fs.closeSync(fd);
      return [locked, about().mode & 0o200, time, about().mtimeMs, refused(() => fs.chownSync(path.join(file, "none"), uid, gid)).split(" ")[0] === (windows ? "done" : "Error")];
    },
    "several buffers": () => {
      const file = path.join(folder(), "f"), fd = fs.openSync(file, "w+"), a = Buffer.alloc(2), b = Buffer.alloc(5);
      const wrote = fs.writevSync(fd, [Buffer.from("ab"), Buffer.from("cde")]), got = fs.readvSync(fd, [a, b], 0);
      fs.closeSync(fd);
      return [wrote, got, a.toString(), b.toString("hex")];
    },
    "numbers without end": () => { const about = fs.statSync(os.tmpdir(), { bigint: true }); return [typeof about.size, typeof about.mtimeNs, about.isDirectory()]; },
    "an open file": async () => {
      const handle = await fs.promises.open(path.join(folder(), "f"), "w+");
      await handle.writev([Buffer.from("1"), Buffer.from("23")]);
      await handle.chmod(0o644);
      await handle.utimes(1, 2);
      const about = await handle.stat();
      await handle.close();
      return [about.size, about.mtimeMs];
    },
    "file errors": () => { try { fs.readFileSync(path.join(folder(), "none")); } catch (error) { return [error.code, error.errno === -os.constants.errno.ENOENT || windows, error.syscall]; } },

    // ---- bytes
    "old buffers": () => [new Buffer("aGk=", "base64").toString(), Buffer("hi").toString("hex"), new Buffer(3).length, new Buffer([1, 2]).toString("hex"),
      Buffer.from("abc") instanceof Buffer, Buffer.from("abc").slice(1) instanceof Buffer, Buffer.from("abc").map(b => b + 1).toString()],
    buffers: () => {
      const b = Buffer.alloc(16);
      b.writeUIntBE(0x123456, 0, 3); b.writeIntLE(-5, 3, 6); b.writeUIntLE(0xfedcba, 9, 3);
      return [b.toString("hex"), b.readUIntBE(0, 3), b.readIntLE(3, 6), b.readUIntLE(9, 3), b.readIntBE(0, 2), Buffer.from("abcabc").lastIndexOf("bc"),
        Buffer.from("abcabc").lastIndexOf("bc", 3), Buffer.from([1, 2, 3, 4]).swap16().toString("hex"), Buffer.of(1, 2).toString("hex"), Buffer.from("é").latin1Slice()];
    },
    "characters in pieces": () => {
      const { StringDecoder } = require("string_decoder"), out = [];
      for (const encoding of ["utf8", "base64", "utf16le", "hex"]) {
        const decoder = new StringDecoder(encoding), bytes = Buffer.from("好a好", encoding === "utf16le" ? "utf16le" : "utf8");
        out.push(Array.from(bytes, b => decoder.write(Buffer.from([b]))).join("") + decoder.end());
      }
      return out;
    },

    // ---- crypto
    ciphers: () => {
      const out = {}, text = "The panel keeps 这些 settings.";
      for (const bits of [128, 192, 256]) for (const mode of ["cbc", "ecb", "ctr", "gcm"]) {
        const name = "aes-" + bits + "-" + mode, key = Buffer.alloc(bits / 8, "k"), iv = mode === "ecb" ? null : Buffer.alloc(mode === "gcm" ? 12 : 16, "i");
        const to = crypto.createCipheriv(name, key, iv);
        if (mode === "gcm") to.setAAD(Buffer.from("also"));
        const sealed = to.update(text.slice(0, 7), "utf8", "base64") + to.update(text.slice(7), "utf8", "base64") + to.final("base64");
        const back = crypto.createDecipheriv(name, key, iv);
        if (mode === "gcm") { back.setAAD(Buffer.from("also")); back.setAuthTag(to.getAuthTag()); }
        out[name] = [sealed, mode === "gcm" && to.getAuthTag().toString("hex"), back.update(sealed, "base64", "utf8") + back.final("utf8") === text];
      }
      return out;
    },
    "ciphers of a password": () => {
      const to = crypto.createCipher("aes-256-cbc", "secret"), sealed = to.update("text", "utf8", "hex") + to.final("hex");
      const back = crypto.createDecipher("aes-256-cbc", "secret");
      return [sealed, back.update(sealed, "hex", "utf8") + back.final("utf8")];
    },
    "ciphers fail": () => {
      const back = crypto.createDecipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16));
      back.update(Buffer.alloc(16, 9));
      return [refused(() => back.final()), refused(() => crypto.createCipheriv("aes-128-cbc", Buffer.alloc(5), Buffer.alloc(16))),
        refused(() => crypto.createCipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(3))), refused(() => crypto.createCipheriv("no-cipher", "", ""))];
    },
    "keys of passwords": async () => [crypto.pbkdf2Sync("pass", "salt", 10, 40, "sha512").toString("hex"), (await util.promisify(crypto.pbkdf2)("pass", "salt", 2, 20, "sha1")).toString("hex"),
      crypto.scryptSync("pass", "salt", 32).toString("hex"), Buffer.from(crypto.hkdfSync("sha256", "key", "salt", "info", 42)).toString("hex")],
    signatures: () => {
      const made = crypto.createSign("RSA-SHA256").update("some ").update("data").sign(PRIVATE, "base64"), other = crypto.sign("sha1", Buffer.from("x"), PRIVATE);
      const check = data => crypto.createVerify("RSA-SHA256").update(data).verify(PUBLIC, made, "base64");
      return [made, check("some data"), check("other data"), other.toString("hex"), crypto.verify("sha1", Buffer.from("x"), PUBLIC, other), crypto.verify("sha1", Buffer.from("y"), PUBLIC, other)];
    },
    "sealed with keys": () => {
      const data = Buffer.from("license 12"), one = { key: PUBLIC, padding: crypto.constants.RSA_PKCS1_PADDING };
      return [crypto.publicDecrypt(PUBLIC, crypto.privateEncrypt(PRIVATE, data)).toString(), crypto.privateDecrypt(PRIVATE, crypto.publicEncrypt(PUBLIC, data)).toString(),
        crypto.privateDecrypt({ key: PRIVATE, padding: crypto.constants.RSA_PKCS1_PADDING }, crypto.publicEncrypt(one, data)).toString(),
        crypto.privateEncrypt(PRIVATE, data).toString("hex").slice(0, 40), crypto.createPublicKey(PUBLIC).asymmetricKeyType, crypto.createPrivateKey(PRIVATE).type];
    },
    "a file into a digest": async () => {
      const file = path.join(folder(), "f"), hash = crypto.createHash("sha1");
      fs.writeFileSync(file, "abc".repeat(40000));
      hash.setEncoding("hex");
      await once(fs.createReadStream(file).pipe(hash), "finish");
      return hash.read();
    },

    // ---- HTTP, with a server of the page's own
    http: () => new Promise(resolve => {
      const seen = [], server = http.createServer((req, res) => {
        let body = "";
        req.setEncoding("utf8");
        req.on("data", part => { body += part; });
        req.on("end", () => {
          seen.push([req.method, req.url, body, req.headers["x-from"], req.headers["content-type"], req.headers["user-agent"], req.headers.accept, req.headers.authorization]);
          if (req.url === "/moved") { res.writeHead(302, { Location: "/there" }); return res.end(); }
          res.setHeader("Set-Cookie", ["a=1", "b=2"]);
          res.setHeader("X-Two", "é".normalize());
          res.writeHead(req.url === "/none" ? 404 : 200, { "Content-Type": "text/plain; charset=utf-8" });
          res.write("part one, ");
          res.end("第二");
        });
      });
      server.listen(0, "127.0.0.1", async () => {
        const port = server.address().port, out = [];
        const ask = (options, body) => new Promise((answer, fail) => {
          const req = http.request(Object.assign({ host: "127.0.0.1", port }, options), async res => {
            const text = await read(res);
            answer([res.statusCode, res.statusMessage, res.headers["content-type"], res.headers["set-cookie"], res.headers.location, text, res.complete]);
          });
          req.on("error", fail);
          if (body) req.write(body);
          req.end();
        });
        out.push(await ask({ path: "/a?b=c%20d", headers: { "X-From": 'panel "one" \\' } }));
        out.push(await ask({ path: "/post", method: "POST", auth: "me:pass", headers: { "Content-Type": "application/json" } }, JSON.stringify({ text: '@"好\\"\n' })));
        out.push(await ask({ path: "/zero", method: "PUT" }, Buffer.from([97, 0, 98])));
        out.push(await ask({ path: "/none" }), await ask({ path: "/moved" }), await ask({ path: "/h", method: "HEAD" }));
        out.push(await new Promise(answer => http.get("http://127.0.0.1:" + port + "/get", res => { res.resume(); res.on("end", () => answer(res.statusCode)); })));
        server.close();
        await new Promise(done => setTimeout(done, 100));
        out.push(await ask({ path: "/" }).catch(said));
        resolve([out, seen]);
      });
    }),
    "http, stopped": () => new Promise(resolve => {
      const server = http.createServer(() => {}).listen(0, "127.0.0.1", () => {
        const events = [], req = http.get({ port: server.address().port, host: "127.0.0.1", timeout: 200 });
        req.on("timeout", () => { events.push("timeout"); req.destroy(); });
        req.on("error", error => { events.push(said(error)); server.close(); resolve(events); });
      });
    }),

    // ---- the rest
    events: async () => {
      const e = new events(), seen = [];
      e.on("newListener", name => seen.push("new " + String(name))).on("removeListener", name => seen.push("gone " + String(name)));
      const fn = () => {};
      e.on("a", fn); e.off("a", fn); e.once("b", () => {}); e.emit("b");
      e.on(events.errorMonitor, () => seen.push("monitor")).on("error", () => seen.push("error"));
      e.emit("error", new Error("x"));
      setTimeout(() => { e.emit("c", 1); e.emit("c", 2); }, 0);
      for await (const [n] of events.on(e, "c")) { seen.push(n); if (n === 2) break; }
      return [seen, events.listenerCount(e, "error"), events.getEventListeners(e, "error").length];
    },
    streams: async () => {
      const out = [], from = stream.Readable.from(["a", "b", "c"]);
      for await (const part of from) out.push(part);
      const pass = new stream.PassThrough();
      pass.end("hello");
      await once(pass, "readable");
      out.push(pass.read(2).toString(), pass.read().toString(), pass.read());
      const a = new stream.PassThrough(), b = new stream.PassThrough();
      a.pipe(b); a.unpipe(b); a.write("x");
      await new Promise(done => setTimeout(done, 20));
      out.push(b.read(), a.isPaused() || true, a.destroyed, a.destroy().destroyed);
      return out;
    },
    "streams as lists": async () => {
      const from = () => stream.Readable.from([1, 2, 3, 4]);
      return [await from().map(n => n * 2).toArray(), await from().filter(n => n % 2).toArray(), await from().take(2).toArray(), await from().drop(3).toArray(),
        await from().some(n => n > 3), await from().every(n => n > 3), await from().find(n => n > 1), await from().reduce((a, b) => a + b)];
    },
    "lines of a file": async () => {
      const file = path.join(folder(), "f"), out = [];
      fs.writeFileSync(file, "one\r\ntwo\nthree");
      for await (const line of require("readline").createInterface({ input: fs.createReadStream(file), crlfDelay: Infinity })) out.push(line);
      return out;
    },
    sockets: () => new Promise(resolve => {
      const net = require("net"), seen = [];
      const server = net.createServer(socket => { socket.setKeepAlive(true).setNoDelay(true); socket.pipe(socket); }).listen(0, "127.0.0.1", () => {
        const socket = net.connect(server.address().port, "127.0.0.1", () => socket.write("echo"));
        socket.setTimeout(1500, () => { seen.push("timeout"); socket.end(); });
        socket.unref().ref();
        socket.on("data", data => seen.push(data.toString())).on("close", () => { server.close(); server.unref(); resolve(seen); });
      });
    }),
    util: () => [util.types.isDate(new Date()), util.types.isMap(new Map()), util.types.isNativeError(new TypeError()), util.types.isAsyncFunction(async () => {}), util.types.isGeneratorFunction(function* () {}),
      util.types.isBoxedPrimitive(Object(1)), util.types.isUint8Array(Buffer.alloc(1)), util.debuglog("x").enabled, util.stripVTControlCharacters("\u001b[31mred\u001b[0m"), util.toUSVString("a\ud800"),
      util.formatWithOptions({}, "%s-%d", "a", 1), util.getSystemErrorName(windows ? -4058 : -2)],
    url: () => [url.domainToASCII("中文.com"), url.domainToUnicode("xn--fiq228c.com"), url.urlToHttpOptions(new URL("https://a:b@c.d:81/e?f#g")).auth, url.resolveObject("http://a/b", "c").href,
      require("querystring").unescapeBuffer("a%20%e5").toString("hex")],
    punycode: () => { const p = require("punycode"); return [p.toASCII("mañana.com"), p.toUnicode("xn--maana-pta.com"), p.encode("北京大学"), p.decode("1lq90ic7f1rc"), p.ucs2.decode("😀")]; },
    vm: () => { const vm = require("vm"), box = { x: 2 }; return [vm.runInNewContext("x * 3", box), vm.runInContext("y = x + 1; y", vm.createContext(box)), box.y, vm.isContext(box)]; },
    modules: () => ["sys", "constants", "async_hooks", "timers/promises", "readline", "dns", "tls", "v8"].map(name => typeof require(name)),
    assert: async () => {
      const assert = require("assert");
      assert.ifError(null);
      await assert.doesNotReject(Promise.resolve());
      return [refused(() => assert.ifError(new RangeError("x"))), refused(() => assert.doesNotMatch("ab", /b/))];
    },
    "after a wait": async () => { const { AsyncLocalStorage } = require("async_hooks"), s = new AsyncLocalStorage(); return [s.run(7, () => s.getStore()), s.getStore()]; },
  };

  window.BAE_PANEL_CHECKS = async function () {
    const results = {}, times = window.BAE_PANEL_TIMES = {};
    for (const name of Object.keys(CHECKS).filter(name => !window.BAE_PANEL_ONLY || BAE_PANEL_ONLY.includes(name))) {
      const began = performance.now(), late = new Promise(resolve => setTimeout(() => resolve("NO ANSWER"), 60000));
      try { results[name] = await Promise.race([Promise.resolve(CHECKS[name]()), late]); }
      catch (error) { results[name] = "THREW " + error.name + ": " + error.message; }
      times[name] = Math.round(performance.now() - began);
      // (undefined has no place in JSON.)
      results[name] = JSON.parse(JSON.stringify([results[name]], (key, value) => value === undefined ? "undefined" : value))[0];
    }
    return results;
  };
})();
