// More of Node for CEP pages, on what node.js has: programs, the computer, ciphers and
// keys, HTTP as a program does it (a page may not read every answer), and what is left of
// the smaller modules. Node 17.7.2, which After Effects 26 has, is what it goes by; the
// names BAE has nothing for say so in its log when a page calls them (`lacks`).
(function (BAE) {
  "use strict";
  const node = window.__bae_node;
  delete window.__bae_node;
  if (!node) return;
  const { host, builtins, core, lacks, missing, Buffer, EventEmitter, StringDecoder, Stream, bytesOf, later } = node;
  const { Readable, Writable, Transform } = Stream;
  const { fs, os, path, process, crypto, util, url, timers, assert, net, dns } = builtins;
  const windows = BAE.platform === "win32";
  const coded = (error, code, more) => Object.assign(error, { code }, more);
  const named = text => text.split(" ");

  // ---- os ----

  // What stays as it is; the rest is asked for each time.
  let known;
  const now = () => host("util/system").data;
  const computer = () => known || (known = now());
  const maskOf = (prefix, bits) => Array.from({ length: bits / 8 }, (_, i) =>
    (0xff00 >> Math.min(8, Math.max(0, prefix - i * 8))) & 0xff);
  const v6Mask = prefix => {
    const bytes = maskOf(prefix, 128), words = [];
    for (let i = 0; i < 16; i += 2) words.push(((bytes[i] << 8) | bytes[i + 1]).toString(16));
    const text = words.join(":").replace(/(^|:)0(:0)+$/, "::");
    return text === ":::" ? "::" : text;
  };
  // C's numbers: the first 34 are the same everywhere.
  const LOW = named("EPERM ENOENT ESRCH EINTR EIO ENXIO E2BIG ENOEXEC EBADF ECHILD EDEADLK ENOMEM EACCES EFAULT ENOTBLK " +
    "EBUSY EEXIST EXDEV ENODEV ENOTDIR EISDIR EINVAL ENFILE EMFILE ENOTTY ETXTBSY EFBIG ENOSPC ESPIPE EROFS EMLINK " +
    "EPIPE EDOM ERANGE");
  const errnos = {};
  LOW.forEach((name, i) => { errnos[name] = i + 1; });
  delete errnos.ENOTBLK;
  if (windows) {
    named("EADDRINUSE EADDRNOTAVAIL EAFNOSUPPORT EALREADY EBADMSG ECANCELED ECONNABORTED ECONNREFUSED ECONNRESET " +
      "EDESTADDRREQ EHOSTUNREACH EIDRM EINPROGRESS EISCONN ELOOP EMSGSIZE ENETDOWN ENETRESET ENETUNREACH ENOBUFS ENODATA " +
      "ENOLINK ENOMSG ENOPROTOOPT ENOSR ENOSTR ENOTCONN ENOTRECOVERABLE ENOTSOCK ENOTSUP EOPNOTSUPP EOTHER EOVERFLOW " +
      "EOWNERDEAD EPROTO EPROTONOSUPPORT EPROTOTYPE ETIME ETIMEDOUT ETXTBSY EWOULDBLOCK")
      .forEach((name, i) => { errnos[name] = 100 + i; });
    Object.assign(errnos, { EAGAIN: 11, EDEADLK: 36, ENAMETOOLONG: 38, ENOLCK: 39, ENOSYS: 40, ENOTEMPTY: 41, EILSEQ: 42 });
    for (const name of ["ENOTRECOVERABLE", "EOTHER", "EOWNERDEAD"]) delete errnos[name];
  } else {
    Object.assign(errnos, {
      EAGAIN: 35, EWOULDBLOCK: 35, EINPROGRESS: 36, EALREADY: 37, ENOTSOCK: 38, EDESTADDRREQ: 39, EMSGSIZE: 40, EPROTOTYPE: 41,
      ENOPROTOOPT: 42, EPROTONOSUPPORT: 43, ENOTSUP: 45, EAFNOSUPPORT: 47, EADDRINUSE: 48, EADDRNOTAVAIL: 49, ENETDOWN: 50,
      ENETUNREACH: 51, ENETRESET: 52, ECONNABORTED: 53, ECONNRESET: 54, ENOBUFS: 55, EISCONN: 56, ENOTCONN: 57, ETIMEDOUT: 60,
      ECONNREFUSED: 61, ELOOP: 62, ENAMETOOLONG: 63, EHOSTUNREACH: 65, ENOTEMPTY: 66, EDQUOT: 69, ESTALE: 70, ENOLCK: 77,
      ENOSYS: 78, EOVERFLOW: 84, ECANCELED: 89, EIDRM: 90, ENOMSG: 91, EILSEQ: 92, EBADMSG: 94, EMULTIHOP: 95, ENODATA: 96,
      ENOLINK: 97, ENOSR: 98, ENOSTR: 99, EPROTO: 100, ETIME: 101, EOPNOTSUPP: 102,
    });
  }
  const signals = windows
    ? { SIGHUP: 1, SIGINT: 2, SIGILL: 4, SIGABRT: 22, SIGFPE: 8, SIGKILL: 9, SIGSEGV: 11, SIGTERM: 15, SIGBREAK: 21, SIGWINCH: 28 }
    : { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGILL: 4, SIGTRAP: 5, SIGABRT: 6, SIGIOT: 6, SIGBUS: 10, SIGFPE: 8, SIGKILL: 9,
        SIGUSR1: 30, SIGSEGV: 11, SIGUSR2: 31, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15, SIGCHLD: 20, SIGCONT: 19, SIGSTOP: 17,
        SIGTSTP: 18, SIGTTIN: 21, SIGTTOU: 22, SIGURG: 16, SIGXCPU: 24, SIGXFSZ: 25, SIGVTALRM: 26, SIGPROF: 27, SIGWINCH: 28,
        SIGIO: 23, SIGINFO: 29, SIGSYS: 12 };
  const signalName = number => Object.keys(signals).find(name => signals[name] === number) || null;
  function signalNumber(signal) {
    if (signal === undefined) return signals.SIGTERM;
    const number = typeof signal === "number" ? signal : signals[signal];
    if (number === undefined) throw coded(new TypeError("Unknown signal: " + signal), "ERR_UNKNOWN_SIGNAL");
    return number;
  }
  Object.assign(os, {
    hostname: () => computer().hostname,
    release: () => computer().release,
    version: () => computer().version,
    totalmem: () => computer().total || 0,
    freemem: () => now().free || 0,
    loadavg: () => now().load,
    uptime: () => now().uptime,
    devNull: windows ? "\\\\.\\nul" : "/dev/null",
    getPriority: () => 0,
    cpus() {
      const idle = () => ({ user: 0, nice: 0, sys: 0, idle: 0, irq: 0 });
      const count = navigator.hardwareConcurrency || 1;
      return Array.from({ length: count }, () => ({ model: computer().processor, speed: 0, times: idle() }));
    },
    networkInterfaces() {
      const all = {};
      for (const a of now().addresses) {
        const about = {
          address: a.address, netmask: a.v6 ? v6Mask(a.prefix) : maskOf(a.prefix, 32).join("."),
          family: a.v6 ? "IPv6" : "IPv4", mac: a.mac, internal: a.internal, cidr: a.address + "/" + a.prefix,
        };
        if (a.v6) about.scopeid = a.scope;
        (all[a.name] = all[a.name] || []).push(about);
      }
      return all;
    },
    userInfo(options) {
      const home = windows ? null : fs.statSync(BAE.home, { throwIfNoEntry: false });
      const text = value => value && options && options.encoding === "buffer" ? Buffer.from(value) : value;
      return {
        uid: home ? home.uid : -1, gid: home ? home.gid : -1, username: text(path.basename(BAE.home)),
        homedir: text(BAE.home), shell: text(windows ? null : process.env.SHELL || null),
      };
    },
    constants: {
      UV_UDP_REUSEADDR: 4,
      dlopen: windows ? {} : { RTLD_LAZY: 1, RTLD_NOW: 2, RTLD_GLOBAL: 8, RTLD_LOCAL: 4 },
      errno: errnos, signals,
      priority: { PRIORITY_LOW: 19, PRIORITY_BELOW_NORMAL: 10, PRIORITY_NORMAL: 0, PRIORITY_ABOVE_NORMAL: -7,
        PRIORITY_HIGH: -14, PRIORITY_HIGHEST: -20 },
    },
  });

  // ---- child_process ----

  // How `options` ask for the program to be started.
  function starting(file, args, options) {
    let command = [String(file)].concat((args || []).map(String)), verbatim = !!options.windowsVerbatimArguments;
    if (options.shell) {
      const line = command.join(" "), named = typeof options.shell === "string" ? options.shell : null;
      if (!windows) command = [named || "/bin/sh", "-c", line];
      else if (named && !/^(?:.*\\)?cmd(?:\.exe)?$/i.test(named)) command = [named, "-c", line];
      else {
        // cmd takes off the outer quotes and leaves the others as they are.
        command = [named || process.env.ComSpec || "cmd.exe", "/d", "/s", "/c", '"' + line + '"'];
        verbatim = true;
      }
    }
    const cwd = options.cwd ? node.pathText(options.cwd) : process.cwd() !== BAE.cwd ? process.cwd() : undefined;
    let env;
    if (options.env) {
      env = {};
      for (const name in options.env) if (options.env[name] !== undefined) env[name] = String(options.env[name]);
    }
    const stdio = typeof options.stdio === "string" ? [options.stdio, options.stdio, options.stdio] : options.stdio || [];
    return { args: command, cwd, env, verbatim, bytes: true, ignore: [0, 1, 2].map(i => stdio[i] === "ignore") };
  }
  function notStarted(start, answer, syscall) {
    const code = answer.code || "ENOENT";
    return coded(new Error(syscall + " " + code), code,
      { errno: node.errno[code], syscall, path: start.args[0], spawnargs: start.args.slice(1) });
  }

  class ChildProcess extends EventEmitter {
    constructor() {
      super();
      Object.assign(this, { stdin: null, stdout: null, stderr: null, exitCode: null, signalCode: null, killed: false,
        connected: false });
    }
    get stdio() { return [this.stdin, this.stdout, this.stderr]; }
    // What was started runs on without BAE as with it.
    ref() {}
    unref() {}
    disconnect() {}
    kill(signal) {
      const number = signalNumber(signal);
      if (this.pid === undefined || this.exitCode !== null || this.signalCode !== null) return false;
      const done = !host("process/signal", { pid: this.pid, signal: number }).err;
      if (done && number) {
        this.killed = true;
        // (Windows has no signals: the one that ended it is known here only.)
        if (windows) this._signal = signalName(number);
      }
      return done;
    }
    spawn(start) {
      this.spawnfile = start.args[0];
      this.spawnargs = start.args;
      const answer = host("process/create", start), pid = answer.data;
      const readable = i => {
        const stream = start.ignore[i] ? null : new Readable();
        if (stream) stream.fd = null;
        return stream;
      };
      this.stdout = readable(1);
      this.stderr = readable(2);
      const streams = [this.stdout, this.stderr].filter(Boolean);
      this.stdin = start.ignore[0] ? null : new Writable({
        write(chunk, encoding, next) {
          const failed = host("process/stdin", { pid, data: chunk.toString("base64"), bytes: true }).err;
          next(failed ? coded(new Error("write EPIPE"), "EPIPE", { syscall: "write" }) : null);
        },
        final(next) { host("process/stdinEnd", { pid }); next(); },
      });
      if (answer.err) {
        queueMicrotask(() => {
          this.emit("error", notStarted(start, answer, "spawn " + start.args[0]));
          streams.forEach(s => s.push(null));
        });
        return this;
      }
      this.pid = pid;
      queueMicrotask(() => this.emit("spawn"));
      const listen = window.cep.process;
      const read = stream => data => { if (stream && !stream.destroyed) stream.push(Buffer.from(data, "base64")); };
      listen.stdout(pid, read(this.stdout));
      listen.stderr(pid, read(this.stderr));
      listen.onquit(pid, end => {
        this.signalCode = this._signal || signalName(end.signal);
        this.exitCode = this._signal ? null : end.code;
        this.emit("exit", this.exitCode, this.signalCode);
        // Closed: also what it wrote has been read, or nobody wants it. Another program it
        // started may go on writing.
        let open = streams.length;
        const closed = () => { if (!--open) this.emit("close", this.exitCode, this.signalCode); };
        if (!open) { open = 1; closed(); }
        const over = () => streams.forEach(stream => {
          if (stream._over) return;
          stream._over = true;
          if (stream.destroyed) return closed();
          stream.once("end", () => { stream.destroy(); closed(); });
          stream.push(null);
          if (!stream._flowing && !stream.listenerCount("readable") && !stream.listenerCount("data")) stream.resume();
        });
        if (!end.open || streams.every(stream => stream.destroyed)) over();
        else window.__bae_cep.processClosed(pid, over);
      });
      return this;
    }
  }

  // (command, args?, options?, callback?)
  function given(args, options, callback) {
    if (!Array.isArray(args)) { callback = options; options = args; args = []; }
    if (typeof options === "function") { callback = options; options = undefined; }
    return { args: args || [], options: options || {}, callback };
  }
  function watched(child, options, late) {
    if (options.timeout > 0) {
      const timer = setTimeout(() => { late(); child.kill(options.killSignal); }, options.timeout);
      child.once("exit", () => clearTimeout(timer));
    }
    if (options.signal) {
      const stop = () => {
        child.kill(options.killSignal);
        child.emit("error", coded(new Error("The operation was aborted"), "ABORT_ERR", { name: "AbortError" }));
      };
      if (options.signal.aborted) queueMicrotask(stop);
      else options.signal.addEventListener("abort", stop, { once: true });
    }
    return child;
  }
  function spawn(file, args, options) {
    const asked = given(args, options);
    return watched(new ChildProcess(), asked.options, () => {}).spawn(starting(file, asked.args, asked.options));
  }
  function failure(command, code, signal, stderr) {
    return Object.assign(new Error("Command failed: " + command + "\n" + stderr), { killed: false, code, signal, cmd: command });
  }
  function execFile(file, args, options, callback) {
    const asked = given(args, options, callback), o = asked.options;
    const command = asked.args.length ? file + " " + asked.args.join(" ") : String(file);
    const encoding = o.encoding === undefined ? "utf8" : o.encoding === "buffer" ? null : o.encoding;
    const child = new ChildProcess(), parts = [[], []];
    let late = false, broken = null;
    const written = i => encoding ? parts[i].join("") : Buffer.concat(parts[i]);
    const done = (code, signal) => {
      if (!asked.callback) return;
      const callback = asked.callback;
      asked.callback = null;
      let error = broken;
      if (!error && (code || signal || late)) error = Object.assign(failure(command, code, signal, written(1)), { killed: late || child.killed });
      callback(error, written(0), written(1));
    };
    child.on("error", error => { broken = Object.assign(error, { cmd: command }); done(); });
    child.on("close", done);
    watched(child, o, () => {
      late = true;
      // What it started itself may have its streams, and goes on.
      child.stdio.slice(1).forEach(stream => stream && stream.destroy());
    }).spawn(starting(file, asked.args, o));
    [child.stdout, child.stderr].forEach((stream, i) => {
      if (!stream) return;
      if (encoding) stream.setEncoding(encoding);
      stream.on("data", chunk => parts[i].push(chunk));
    });
    return child;
  }
  const exec = (command, options, callback) => {
    if (typeof options === "function") { callback = options; options = undefined; }
    const o = Object.assign({}, options, { shell: options && options.shell || true });
    return execFile(command, [], o, callback);
  };
  function spawnSync(file, args, options) {
    const asked = given(args, options), o = asked.options, start = starting(file, asked.args, o);
    const input = o.input === undefined ? "" : bytesOf(o.input, o.encoding === "buffer" ? undefined : o.encoding).toString("base64");
    const answer = host("process/run", Object.assign(start, { input, timeout: o.timeout }));
    if (answer.err) {
      const error = notStarted(start, answer, "spawnSync " + start.args[0]);
      return { error, status: null, signal: null, output: null, pid: 0, stdout: null, stderr: null };
    }
    const ran = answer.data, encoding = o.encoding && o.encoding !== "buffer" ? o.encoding : null;
    const read = (data, i) => {
      if (start.ignore[i]) return null;
      const bytes = Buffer.from(data, "base64");
      return encoding ? bytes.toString(encoding) : bytes;
    };
    const stdout = read(ran.stdout, 1), stderr = read(ran.stderr, 2);
    const result = { pid: ran.pid, output: [null, stdout, stderr], stdout, stderr, status: ran.code,
      signal: ran.late ? o.killSignal || "SIGTERM" : signalName(ran.signal) };
    if (ran.late) result.error = coded(new Error("spawnSync " + start.args[0] + " ETIMEDOUT"), "ETIMEDOUT");
    return result;
  }
  function checked(result, command) {
    if (!result.error && !result.status && !result.signal) return result.stdout;
    const error = result.error || new Error("Command failed: " + command +
      (result.stderr && result.stderr.length ? "\n" + result.stderr.toString() : ""));
    throw Object.assign(error, result, { error: undefined });
  }
  const childProcess = {
    ChildProcess, spawn, exec, execFile, spawnSync,
    execFileSync(file, args, options) {
      const asked = given(args, options);
      return checked(spawnSync(file, asked.args, asked.options), [file].concat(asked.args).join(" "));
    },
    execSync: (command, options) => checked(spawnSync(command, [], Object.assign({}, options, { shell: options && options.shell || true })), command),
  };
  // Promised, both answer with {stdout, stderr}.
  for (const run of [exec, execFile]) {
    run[util.promisify.custom] = function (...args) {
      let child;
      const promise = new Promise((resolve, reject) => {
        child = run(...args, (error, stdout, stderr) => {
          if (error) reject(Object.assign(error, { stdout, stderr }));
          else resolve({ stdout, stderr });
        });
      });
      return Object.assign(promise, { child });
    };
  }
  // It runs a second Node, which BAE has not.
  builtins.child_process = lacks("child_process", childProcess, "fork");

  // ---- process ----

  const user = () => os.userInfo();
  Object.assign(process, {
    release: { name: "node" },
    argv0: "node", ppid: BAE.pid, debugPort: 9229, features: { inspector: false, debug: false, uv: true, ipv6: true },
    config: { target_defaults: {}, variables: {} },
    domain: null, moduleLoadList: [], report: {}, mainModule: window.module,
    versions: Object.assign({ v8: "9.9.115.10", uv: "1.43.0", zlib: "1.2.11", modules: "102", napi: "8", openssl: "3.0.2+quic",
      unicode: "14.0", chromium: "99.0.4844.84" }, process.versions),
    allowedNodeEnvironmentFlags: new Set(),
    kill(pid, signal) {
      if (pid != (pid | 0)) throw coded(new TypeError('The "pid" argument must be of type number.'), "ERR_INVALID_ARG_TYPE");
      const code = host("process/signal", { pid: Number(pid), signal: signalNumber(signal) }).err;
      if (code) throw coded(new Error("kill " + code), code, { errno: node.errno[code], syscall: "kill" });
      return true;
    },
    chdir(folder) {
      const to = path.resolve(String(folder));
      if (!fs.statSync(to, { throwIfNoEntry: false })) throw node.nodeError("ENOENT", "chdir", to);
      node.changeFolder(to);
    },
    cpuUsage: before => {
      const user = Math.round(performance.now() * 1000) - (before ? before.user : 0);
      return { user, system: 0 };
    },
    resourceUsage: () => ({ userCPUTime: Math.round(performance.now() * 1000), systemCPUTime: 0, maxRSS: 0 }),
    getActiveResourcesInfo: () => [],
    hasUncaughtExceptionCaptureCallback: () => !!captured,
    setUncaughtExceptionCaptureCallback: callback => { captured = callback; },
    setSourceMapsEnabled() {},
    openStdin: () => process.stdin,
    assert,
    stdin: Object.assign(new Readable(), { fd: 0, isTTY: false }),
  });
  let captured = null;
  // One listener for all of them, as Node: then the page goes on.
  if (window.addEventListener) window.addEventListener("error", event => {
    if (captured) captured(event.error);
    else if (process.listenerCount("uncaughtException")) process.emit("uncaughtException", event.error, "uncaughtException");
  });
  if (window.addEventListener) window.addEventListener("unhandledrejection", event => {
    if (process.listenerCount("unhandledRejection")) process.emit("unhandledRejection", event.reason, event.promise);
  });
  for (const name of ["stdout", "stderr"]) {
    const write = process[name].write;
    process[name] = Object.assign(new Writable({ write: (chunk, encoding, next) => { write(chunk); next(); } }),
      { fd: name === "stdout" ? 1 : 2, isTTY: false, columns: 80, rows: 24, write });
  }
  if (!windows) Object.assign(process, { getuid: () => user().uid, geteuid: () => user().uid, getgid: () => user().gid,
    getegid: () => user().gid, getgroups: () => [user().gid] });
  lacks("process", process, "binding dlopen abort reallyExit" + (windows ? "" : " initgroups setgroups setegid seteuid setgid setuid"));
  lacks("os", os, "setPriority");

  // ---- fs ----

  Object.assign(fs.constants, {
    UV_FS_SYMLINK_DIR: 1, UV_FS_SYMLINK_JUNCTION: 2, UV_DIRENT_UNKNOWN: 0, UV_DIRENT_FILE: 1, UV_DIRENT_DIR: 2, UV_DIRENT_LINK: 3,
    UV_DIRENT_FIFO: 4, UV_DIRENT_SOCKET: 5, UV_DIRENT_CHAR: 6, UV_DIRENT_BLOCK: 7, S_IFIFO: 4096, UV_FS_COPYFILE_FICLONE: 2,
    UV_FS_COPYFILE_FICLONE_FORCE: 4, UV_FS_O_FILEMAP: windows ? 536870912 : 0,
  });
  if (!windows) Object.assign(fs.constants, { S_IFBLK: 24576, S_IFSOCK: 49152, O_NOCTTY: 131072, O_DIRECTORY: 1048576,
    O_NOFOLLOW: 256, O_SYNC: 128, O_DSYNC: 4194304, O_SYMLINK: 2097152, O_NONBLOCK: 4, S_IRWXG: 56, S_IRGRP: 32, S_IWGRP: 16,
    S_IXGRP: 8, S_IRWXO: 7, S_IROTH: 4, S_IWOTH: 2, S_IXOTH: 1 });
  const isLink = file => fs.lstatSync(file).isSymbolicLink();
  // What a link itself would get is left as it is: there is nothing to be seen of it.
  const ofLinks = change => (file, ...args) => { if (!isLink(file)) change(file, ...args); };
  function each(op, fd, buffers, position) {
    let count = 0;
    for (const buffer of buffers) {
      const at = typeof position === "number" ? position + count : null;
      const n = fs[op + "Sync"](fd, buffer, 0, buffer.byteLength, at);
      count += n;
      if (n < buffer.byteLength) break;
    }
    return count;
  }
  const byPath = {
    chown(file, uid, gid) { node.files("chown", "chown", file, { uid, gid }); },
    lchown(file, uid, gid) { node.files("lchown", "lchown", file, { uid, gid }); },
    lutimes: ofLinks((file, atime, mtime) => fs.utimesSync(file, atime, mtime)),
  };
  // (Node has none on Windows.)
  if (!windows) byPath.lchmod = ofLinks((file, mode) => fs.chmodSync(file, mode));
  else lacks("fs.promises", fs.promises, "lchmod");
  const byNumber = {
    fchmod(fd, mode) { node.descriptor("chmod", { fd, mode: node.modeOf(mode) }); },
    fchown(fd, uid, gid) { node.descriptor("chown", { fd, uid, gid }); },
    futimes(fd, atime, mtime) { node.descriptor("utimes", { fd, atime: node.seconds(atime), mtime: node.seconds(mtime) }); },
  };
  for (const [name, change] of Object.entries(Object.assign({}, byPath, byNumber))) {
    fs[name + "Sync"] = change;
    fs[name] = (...args) => {
      const callback = args.pop();
      later(() => change(...args), callback);
    };
    if (name in byPath) fs.promises[name] = async (...args) => change(...args);
  }
  for (const [name, op] of [["readv", "read"], ["writev", "write"]]) {
    fs[name + "Sync"] = (fd, buffers, position) => each(op, fd, buffers, position);
    fs[name] = (fd, buffers, position, callback) => {
      if (typeof position === "function") { callback = position; position = null; }
      later(() => each(op, fd, buffers, position), (error, n) => callback(error, n, buffers));
    };
  }
  fs.FileReadStream = fs.ReadStream;
  fs.FileWriteStream = fs.WriteStream;
  fs.promises.watch = async function* (file, options) {
    const seen = [], watcher = fs.watch(file, options || {}, (eventType, filename) => { seen.push({ eventType, filename }); wake(); });
    let wake = () => {};
    const stop = options && options.signal;
    if (stop) stop.addEventListener("abort", () => wake());
    try {
      while (!(stop && stop.aborted)) {
        while (seen.length) yield seen.shift();
        await new Promise(resolve => { wake = resolve; });
      }
      throw coded(new Error("The operation was aborted"), "ABORT_ERR", { name: "AbortError" });
    } finally { watcher.close(); }
  };
  Object.assign(node.FileHandle.prototype, {
    async chmod(mode) { fs.fchmodSync(this.fd, mode); },
    async chown(uid, gid) { fs.fchownSync(this.fd, uid, gid); },
    async utimes(atime, mtime) { fs.futimesSync(this.fd, atime, mtime); },
    async readv(buffers, position) { return { bytesRead: each("read", this.fd, buffers, position), buffers }; },
    async writev(buffers, position) { return { bytesWritten: each("write", this.fd, buffers, position), buffers }; },
    createReadStream(options) { return fs.createReadStream(null, Object.assign({}, options, { fd: this.fd })); },
    createWriteStream(options) { return fs.createWriteStream(null, Object.assign({}, options, { fd: this.fd })); },
  });
  // Stats of numbers without end, for those who ask.
  for (const name of ["statSync", "lstatSync", "fstatSync"]) {
    const plain = fs[name];
    fs[name] = function (file, options) {
      const about = plain(file, options);
      if (!about || !(options && options.bigint)) return about;
      for (const key of Object.keys(about)) {
        if (typeof about[key] !== "number") continue;
        if (key.endsWith("Ms")) about[key.slice(0, -2) + "Ns"] = BigInt(Math.round(about[key] * 1000)) * 1000n;
        about[key] = BigInt(Math.floor(about[key]));
      }
      return about;
    };
  }

  // ---- crypto ----

  const padding = { RSA_PKCS1_PADDING: 1, RSA_NO_PADDING: 3, RSA_PKCS1_OAEP_PADDING: 4, RSA_X931_PADDING: 5, RSA_PKCS1_PSS_PADDING: 6 };
  crypto.constants = Object.assign({ RSA_PSS_SALTLEN_DIGEST: -1, RSA_PSS_SALTLEN_MAX_SIGN: -2, RSA_PSS_SALTLEN_AUTO: -2,
    TLS1_VERSION: 769, TLS1_1_VERSION: 770, TLS1_2_VERSION: 771, TLS1_3_VERSION: 772 }, padding);
  const math = (op, args) => {
    const sent = {};
    for (const key in args) sent[key] = ArrayBuffer.isView(args[key]) ? Buffer.from(args[key]).toString("base64") : args[key];
    const answer = host("util/" + op, sent);
    if (answer.err) throw coded(new Error("Invalid argument for " + op), "ERR_INVALID_ARG_VALUE");
    return answer.data;
  };
  const back = text => Buffer.from(text, "base64");

  const CIPHERS = [];
  for (const mode of ["cbc", "ctr", "ecb", "gcm"]) for (const bits of [128, 192, 256]) CIPHERS.push("aes-" + bits + "-" + mode);
  function cipherNamed(name) {
    let known = String(name).toLowerCase().replace(/^id-aes(\d+)-/, "aes-$1-");
    if (/^aes\d+$/.test(known)) known = "aes-" + known.slice(3) + "-cbc";
    if (!CIPHERS.includes(known)) {
      missing("crypto cipher " + name);
      throw coded(new Error("Unknown cipher"), "ERR_CRYPTO_UNKNOWN_CIPHER");
    }
    return { name: known, bytes: Number(known.slice(4, 7)) / 8, mode: known.slice(8) };
  }
  const next = counter => {
    for (let i = 15; i >= 0 && ++counter[i] === 256; i--) counter[i] = 0;
    return counter;
  };
  // Whole blocks go through BAE as they come; what is left over waits.
  class Cipher extends Transform {
    constructor(decrypt, name, key, iv) {
      super();
      const about = cipherNamed(name);
      key = key instanceof KeyObject ? key.export() : bytesOf(key);
      iv = iv === null || iv === undefined ? Buffer.alloc(0) : bytesOf(iv);
      if (key.length !== about.bytes) throw coded(new RangeError("Invalid key length"), "ERR_CRYPTO_INVALID_KEYLEN");
      if (about.mode === "gcm" ? !iv.length : iv.length !== (about.mode === "ecb" ? 0 : 16)) {
        throw coded(new TypeError("Invalid initialization vector"), "ERR_CRYPTO_INVALID_IV");
      }
      Object.assign(this, { _decrypt: decrypt, _mode: about.mode, _key: key, _iv: iv, _start: iv, _left: Buffer.alloc(0),
        _padded: about.mode === "cbc" || about.mode === "ecb", _also: Buffer.alloc(0), _sealed: [], _texts: null });
      if (about.mode === "gcm") {
        this._iv = Buffer.from(Array.from(back(this._tag(iv).start)));
        next(this._iv);
      }
    }
    _tag(iv) { return math("aes", { key: this._key, mode: "gcm", iv, also: this._also || Buffer.alloc(0), data: Buffer.concat(this._sealed || []) }); }
    _pass(data) {
      if (!data.length) return data;
      const mode = this._mode === "gcm" ? "ctr" : this._mode;
      const ran = math("aes", { key: this._key, mode, decrypt: this._decrypt, iv: this._iv, data });
      this._iv = back(ran.iv);
      const out = back(ran.out);
      if (this._mode === "gcm") this._sealed.push(this._decrypt ? data : out);
      return out;
    }
    _text(out, encoding, last) {
      if (!encoding || encoding === "buffer") return out;
      this._texts = this._texts || new StringDecoder(encoding);
      return this._texts.write(out) + (last ? this._texts.end() : "");
    }
    update(data, from, to) {
      const all = Buffer.concat([this._left, bytesOf(data, from)]);
      let whole = all.length - (all.length % 16);
      // The last block tells how much of it is text.
      if (this._decrypt && this._padded && whole && whole === all.length) whole -= 16;
      this._left = all.subarray(whole);
      return this._text(this._pass(all.subarray(0, whole)), to, false);
    }
    final(to) {
      if (this._done) throw coded(new Error("Unsupported state"), "ERR_CRYPTO_INVALID_STATE");
      this._done = true;
      let left = this._left;
      const blocks = this._mode === "cbc" || this._mode === "ecb";
      if (blocks && this._padded && !this._decrypt) {
        const n = 16 - left.length;
        left = Buffer.concat([left, Buffer.alloc(n, n)]);
      }
      if (blocks && (left.length % 16 || this._decrypt && this._padded && !left.length)) {
        throw coded(new Error("error:1C80006B:Provider routines::wrong final block length"), "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH",
          { library: "Provider routines", reason: "wrong final block length" });
      }
      let out = this._pass(left);
      if (blocks && this._padded && this._decrypt) {
        const n = out[15];
        if (!n || n > 16 || out.subarray(16 - n).some(b => b !== n)) {
          throw coded(new Error("error:1C800064:Provider routines::bad decrypt"), "ERR_OSSL_BAD_DECRYPT",
            { library: "Provider routines", reason: "bad decrypt" });
        }
        out = out.subarray(0, 16 - n);
      }
      if (this._mode === "gcm") {
        const tag = back(this._tag(this._start).tag);
        if (!this._decrypt) this._made = tag;
        else if (!this._made || !tag.subarray(0, this._made.length).equals(this._made)) {
          throw new Error("Unsupported state or unable to authenticate data");
        }
      }
      return this._text(out, to, true);
    }
    setAutoPadding(on) { this._padded = on !== false && (this._mode === "cbc" || this._mode === "ecb"); return this; }
    setAAD(also) { this._also = Buffer.concat([this._also, bytesOf(also)]); return this; }
    setAuthTag(tag) { this._made = bytesOf(tag); return this; }
    getAuthTag() {
      if (!this._made) throw coded(new Error("Invalid state for operation getAuthTag"), "ERR_CRYPTO_INVALID_STATE");
      return this._made;
    }
    _transform(chunk, encoding, next) { next(null, this.update(chunk)); }
    _flush(next) {
      let out;
      try { out = this.final(); } catch (error) { return next(error); }
      next(null, out);
    }
  }
  // The key and iv of a password, as OpenSSL made them.
  function stretched(name, password) {
    const about = cipherNamed(name), wanted = about.bytes + (about.mode === "ecb" ? 0 : 16);
    let all = Buffer.alloc(0), last = Buffer.alloc(0);
    while (all.length < wanted) {
      last = node.digestOf("md5", Buffer.concat([last, bytesOf(password)]));
      all = Buffer.concat([all, last]);
    }
    return [all.subarray(0, about.bytes), about.mode === "ecb" ? null : all.subarray(about.bytes, wanted)];
  }

  // Keys: DER, or DER in PEM.
  function elements(bytes) {
    const list = [];
    for (let at = 0; at < bytes.length;) {
      const tag = bytes[at++];
      let length = bytes[at++];
      if (length & 0x80) {
        let n = length & 0x7f;
        for (length = 0; n--;) length = length * 256 + bytes[at++];
      }
      if (!(at + length <= bytes.length)) throw coded(new Error("error:1E08010C:DECODER routines::unsupported"), "ERR_OSSL_UNSUPPORTED");
      list.push({ tag, body: bytes.subarray(at, at + length) });
      at += length;
    }
    return list;
  }
  const RSA = "2a864886f70d010101";
  const number = element => element.body[0] === 0 ? element.body.subarray(1) : element.body;
  const whole = (n, e, d) => ({ n: number(n), e: number(e), d: d && number(d) });
  function rsaOf(der) {
    const top = elements(der)[0], inside = elements(top.body);
    const ofRsa = algorithm => {
      if (elements(algorithm.body)[0].body.toString("hex") !== RSA) throw missing("crypto key that is not of RSA");
    };
    const spki = parts => {
      ofRsa(parts[0]);
      const pair = elements(elements(parts[1].body.subarray(1))[0].body);
      return whole(pair[0], pair[1]);
    };
    if (inside[0].tag === 0x30 && inside[1].tag === 0x03) return spki(inside);
    if (inside[0].tag === 0x30) {
      // A certificate: the key follows its owner.
      const about = elements(inside[0].body);
      return spki(elements(about[about[0].tag === 0xa0 ? 6 : 5].body));
    }
    if (inside.length === 2) return whole(inside[0], inside[1]);
    if (inside[1].tag === 0x30) {
      ofRsa(inside[1]);
      return rsaOf(inside[2].body);
    }
    return whole(inside[1], inside[2], inside[3]);
  }
  class KeyObject {
    constructor(type, data) {
      this.type = type;
      Object.defineProperty(this, "_data", { value: data });
      if (type !== "secret") this.asymmetricKeyType = "rsa";
      else this.symmetricKeySize = data.length;
    }
    export() {
      if (this.type !== "secret") throw missing("crypto.KeyObject.export of a key pair");
      return Buffer.from(this._data);
    }
  }
  function keyOf(given) {
    if (given && given.key !== undefined && !(given instanceof KeyObject)) given = given.key;
    if (given instanceof KeyObject) return given._data;
    let bytes = bytesOf(given);
    const pem = /-----BEGIN ([A-Z ]+)-----([^-]+)-----END/.exec(bytes.toString("latin1"));
    if (pem) {
      if (/ENCRYPTED/.test(pem[1] + pem[2])) throw missing("crypto key behind a password");
      bytes = back(pem[2]);
    }
    return rsaOf(bytes);
  }
  const power = (base, exponent, modulus) => back(math("power", { base, exponent, modulus }));
  const INFOS = {
    md5: "3020300c06082a864886f70d020505000410", sha1: "3021300906052b0e03021a05000414",
    sha224: "302d300d06096086480165030402040500041c", sha256: "3031300d060960864801650304020105000420",
    sha384: "3041300d060960864801650304020205000430", sha512: "3051300d060960864801650304020305000440",
  };
  const badly = () => coded(new Error("error:0200009F:rsa routines::pkcs decoding error"), "ERR_OSSL_RSA_PKCS_DECODING_ERROR");
  // PKCS #1, 1.5: type 1 for what is signed, 2 for what is sent.
  function padded(kind, data, size) {
    const n = size - data.length - 3;
    if (n < 8) throw coded(new Error("error:0200006E:rsa routines::data too large for key size"), "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE");
    const fill = kind === 1 ? Buffer.alloc(n, 0xff) : crypto.randomBytes(n).map(b => b || 1);
    return Buffer.concat([Buffer.from([0, kind]), fill, Buffer.from([0]), data]);
  }
  function unpadded(kind, block) {
    const end = block.indexOf(0, 2);
    if (block[0] !== 0 || block[1] !== kind || end < 10) throw badly();
    return Buffer.from(block.subarray(end + 1));
  }
  function mask(hash, seed, length) {
    const parts = [];
    for (let i = 0; parts.length * node.digestOf(hash, Buffer.alloc(0)).length < length; i++) {
      const count = Buffer.alloc(4);
      count.writeUInt32BE(i);
      parts.push(node.digestOf(hash, Buffer.concat([seed, count])));
    }
    return Buffer.concat(parts).subarray(0, length);
  }
  const mixed = (a, b) => a.map((x, i) => x ^ b[i]);
  function oaep(data, size, hash, label) {
    const start = node.digestOf(hash, label), n = size - data.length - 2 * start.length - 2;
    if (n < 0) throw coded(new Error("error:0200006E:rsa routines::data too large for key size"), "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE");
    const block = Buffer.concat([start, Buffer.alloc(n), Buffer.from([1]), data]), seed = crypto.randomBytes(start.length);
    const hidden = mixed(block, mask(hash, seed, block.length));
    return Buffer.concat([Buffer.from([0]), mixed(seed, mask(hash, hidden, seed.length)), hidden]);
  }
  function unoaep(block, hash, label) {
    const start = node.digestOf(hash, label), n = start.length, hidden = block.subarray(1 + n);
    const seed = mixed(block.subarray(1, 1 + n), mask(hash, hidden, n)), data = mixed(hidden, mask(hash, seed, hidden.length));
    let end = n;
    while (data[end] === 0) end++;
    if (block[0] !== 0 || !data.subarray(0, n).equals(start) || data[end] !== 1) {
      throw coded(new Error("error:02000079:rsa routines::oaep decoding error"), "ERR_OSSL_RSA_OAEP_DECODING_ERROR");
    }
    return Buffer.from(data.subarray(end + 1));
  }
  // One of the four: with which half of the key, whether it seals, and the padding it takes.
  function rsa(half, seals, usual) {
    return function (given, buffer) {
      const key = keyOf(given), how = given.padding || usual, size = key.n.length, kind = half === "d" === seals ? 1 : 2;
      if (half === "d" && !key.d) throw coded(new TypeError("Invalid key object type public, expected private."), "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE");
      const hash = node.hashName(given.oaepHash || "sha1"), label = given.oaepLabel ? bytesOf(given.oaepLabel) : Buffer.alloc(0);
      if (![1, 3, 4].includes(how)) throw missing("crypto RSA padding " + how);
      const data = bytesOf(buffer);
      const base = !seals || how === padding.RSA_NO_PADDING ? data
        : how === padding.RSA_PKCS1_OAEP_PADDING ? oaep(data, size, hash, label) : padded(kind, data, size);
      const out = power(base, key[half], key.n);
      if (seals || how === padding.RSA_NO_PADDING) return out;
      return how === padding.RSA_PKCS1_OAEP_PADDING ? unoaep(out, hash, label) : unpadded(kind, out);
    };
  }
  const encoded = (hash, data, size) => padded(1, Buffer.concat([Buffer.from(INFOS[hash], "hex"), node.digestOf(hash, data)]), size);
  const usualPadding = key => { if (key && key.padding && key.padding !== 1) throw missing("crypto signature with padding " + key.padding); };
  function sign(algorithm, data, key) {
    usualPadding(key);
    const { n, d } = keyOf(key);
    if (!d) throw coded(new TypeError("Invalid key object type public, expected private."), "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE");
    return power(encoded(node.hashName(algorithm), bytesOf(data), n.length), d, n);
  }
  function verify(algorithm, data, key, signature) {
    usualPadding(key);
    const { n, e } = keyOf(key), sealed = bytesOf(signature);
    if (sealed.length !== n.length || sealed.compare(n) >= 0) return false;
    return power(sealed, e, n).equals(encoded(node.hashName(algorithm), bytesOf(data), n.length));
  }
  class Signing extends Writable {
    constructor(algorithm) {
      super({ write: (chunk, encoding, next) => { this.update(chunk); next(); } });
      this._algorithm = node.hashName(algorithm);
      this._parts = [];
    }
    update(data, encoding) { this._parts.push(bytesOf(data, encoding)); return this; }
  }
  class Sign extends Signing {
    sign(key, encoding) {
      const made = sign(this._algorithm, Buffer.concat(this._parts), key);
      return encoding ? made.toString(encoding) : made;
    }
  }
  class Verify extends Signing {
    verify(key, signature, encoding) {
      return verify(this._algorithm, Buffer.concat(this._parts), key, bytesOf(signature, encoding));
    }
  }
  const derive = (password, salt, rounds, length, digest) => {
    const alg = node.hashName(digest);
    if (!(rounds > 0)) throw coded(new RangeError('The value of "iterations" is out of range.'), "ERR_OUT_OF_RANGE");
    return back(math("pbkdf2", { alg, password: bytesOf(password), salt: bytesOf(salt), rounds, length }));
  };
  function scrypt(password, salt, length, options = {}) {
    const cost = options.N || options.cost || 16384, size = options.r || options.blockSize || 8, lanes = options.p || options.parallelization || 1;
    if (128 * cost * size > (options.maxmem || 32 * 1024 * 1024)) {
      throw coded(new RangeError("Invalid scrypt params: memory limit exceeded"), "ERR_CRYPTO_INVALID_SCRYPT_PARAMS");
    }
    return back(math("scrypt", { password: bytesOf(password), salt: bytesOf(salt), length, cost, size, lanes }));
  }
  function hkdf(digest, key, salt, info, length) {
    const hash = node.hashName(digest), mac = (key, ...parts) => {
      const mac = crypto.createHmac(hash, key);
      parts.forEach(part => mac.update(part));
      return mac.digest();
    };
    const start = mac(bytesOf(salt), key instanceof KeyObject ? key.export() : bytesOf(key));
    let out = Buffer.alloc(0), last = Buffer.alloc(0);
    for (let i = 1; out.length < length; i++) {
      last = mac(start, last, bytesOf(info), Buffer.from([i]));
      out = Buffer.concat([out, last]);
    }
    return new Uint8Array(out.subarray(0, length)).buffer;
  }
  // The forms with a callback, for those that come last.
  const answered = run => (...args) => { const callback = args.pop(); later(() => run(...args), callback); };
  Object.assign(crypto, {
    KeyObject, Sign, Verify, Hash: Object.getPrototypeOf(crypto.createHash("md5")).constructor,
    Hmac: Object.getPrototypeOf(crypto.createHmac("md5", "")).constructor,
    createCipheriv: (name, key, iv) => new Cipher(false, name, key, iv),
    createDecipheriv: (name, key, iv) => new Cipher(true, name, key, iv),
    createCipher: (name, password) => new Cipher(false, name, ...stretched(name, password)),
    createDecipher: (name, password) => new Cipher(true, name, ...stretched(name, password)),
    Cipher, Cipheriv: Cipher, Decipher: Cipher, Decipheriv: Cipher,
    getCiphers: () => CIPHERS.slice(),
    getCipherInfo(name) {
      if (!CIPHERS.includes(name)) return undefined;
      const about = cipherNamed(name), info = { mode: about.mode, name: about.name, nid: 0, keyLength: about.bytes };
      if (about.mode === "cbc" || about.mode === "ecb") info.blockSize = 16;
      if (about.mode !== "ecb") info.ivLength = about.mode === "gcm" ? 12 : 16;
      return info;
    },
    createSecretKey: (key, encoding) => new KeyObject("secret", bytesOf(key, encoding)),
    createPublicKey: key => new KeyObject("public", Object.assign({}, keyOf(key), { d: undefined })),
    createPrivateKey: key => new KeyObject("private", keyOf(key)),
    createSign: algorithm => new Sign(algorithm),
    createVerify: algorithm => new Verify(algorithm),
    sign(algorithm, data, key, callback) {
      if (!callback) return sign(algorithm, data, key);
      later(() => sign(algorithm, data, key), callback);
    },
    verify(algorithm, data, key, signature, callback) {
      if (!callback) return verify(algorithm, data, key, signature);
      later(() => verify(algorithm, data, key, signature), callback);
    },
    publicEncrypt: rsa("e", true, padding.RSA_PKCS1_OAEP_PADDING), privateDecrypt: rsa("d", false, padding.RSA_PKCS1_OAEP_PADDING),
    privateEncrypt: rsa("d", true, padding.RSA_PKCS1_PADDING), publicDecrypt: rsa("e", false, padding.RSA_PKCS1_PADDING),
    pbkdf2Sync: derive, pbkdf2: answered(derive), scryptSync: scrypt, scrypt: answered(scrypt), hkdfSync: hkdf, hkdf: answered(hkdf),
    randomFill(buffer, ...args) {
      const callback = args.pop(), [offset = 0, size = buffer.byteLength - offset] = args;
      later(() => {
        window.crypto.getRandomValues(new Uint8Array(buffer.buffer, buffer.byteOffset + offset, size));
        return buffer;
      }, callback);
    },
    prng: crypto.randomBytes, pseudoRandomBytes: crypto.randomBytes, rng: crypto.randomBytes,
    getCurves: () => [], getFips: () => 0, setEngine() {}, setFips() {}, fips: false, DEFAULT_ENCODING: "buffer",
    secureHeapUsed: () => ({ total: 0, used: 0, utilization: 0, min: 0 }), subtle: (window.crypto || {}).subtle,
  });
  lacks("crypto", crypto, "checkPrime checkPrimeSync createDiffieHellman createDiffieHellmanGroup createECDH diffieHellman " +
    "generatePrime generatePrimeSync getDiffieHellman generateKeyPair generateKeyPairSync generateKey generateKeySync Certificate " +
    "DiffieHellman DiffieHellmanGroup ECDH X509Certificate");

  // ---- http, https ----

  const STATUS_CODES = {};
  for (const line of ("100 Continue|101 Switching Protocols|102 Processing|103 Early Hints|200 OK|201 Created|202 Accepted|" +
    "203 Non-Authoritative Information|204 No Content|205 Reset Content|206 Partial Content|207 Multi-Status|208 Already Reported|" +
    "226 IM Used|300 Multiple Choices|301 Moved Permanently|302 Found|303 See Other|304 Not Modified|305 Use Proxy|" +
    "307 Temporary Redirect|308 Permanent Redirect|400 Bad Request|401 Unauthorized|402 Payment Required|403 Forbidden|404 Not Found|" +
    "405 Method Not Allowed|406 Not Acceptable|407 Proxy Authentication Required|408 Request Timeout|409 Conflict|410 Gone|" +
    "411 Length Required|412 Precondition Failed|413 Payload Too Large|414 URI Too Long|415 Unsupported Media Type|" +
    "416 Range Not Satisfiable|417 Expectation Failed|418 I'm a Teapot|421 Misdirected Request|422 Unprocessable Entity|423 Locked|" +
    "424 Failed Dependency|425 Too Early|426 Upgrade Required|428 Precondition Required|429 Too Many Requests|" +
    "431 Request Header Fields Too Large|451 Unavailable For Legal Reasons|500 Internal Server Error|501 Not Implemented|" +
    "502 Bad Gateway|503 Service Unavailable|504 Gateway Timeout|505 HTTP Version Not Supported|506 Variant Also Negotiates|" +
    "507 Insufficient Storage|508 Loop Detected|509 Bandwidth Limit Exceeded|510 Not Extended|511 Network Authentication Required").split("|")) {
    STATUS_CODES[line.slice(0, 3)] = line.slice(4);
  }
  const METHODS = named("ACL BIND CHECKOUT CONNECT COPY DELETE GET HEAD LINK LOCK M-SEARCH MERGE MKACTIVITY MKCALENDAR MKCOL MOVE " +
    "NOTIFY OPTIONS PATCH POST PROPFIND PROPPATCH PURGE PUT REBIND REPORT SEARCH SOURCE SUBSCRIBE TRACE UNBIND UNLINK UNLOCK UNSUBSCRIBE");
  function validateHeaderName(name) {
    if (typeof name !== "string" || !/^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/.test(name)) {
      throw coded(new TypeError('Header name must be a valid HTTP token ["' + name + '"]'), "ERR_INVALID_HTTP_TOKEN");
    }
  }
  function validateHeaderValue(name, value) {
    if (value === undefined) throw coded(new TypeError('Invalid value "undefined" for header "' + name + '"'), "ERR_HTTP_INVALID_HEADER_VALUE");
    if (/[^\t\x20-\x7e\x80-\xff]/.test(String(value))) {
      throw coded(new TypeError('Invalid character in header content ["' + name + '"]'), "ERR_INVALID_CHAR");
    }
  }
  // Headers as both sides of HTTP keep them: by their name in small letters, as written.
  class Outgoing extends Writable {
    constructor(options) {
      super(options);
      this._headers = new Map();
      this.headersSent = false;
      this.finished = false;
    }
    setHeader(name, value) {
      validateHeaderName(name);
      [].concat(value).forEach(one => validateHeaderValue(name, one));
      if (this.headersSent) throw coded(new Error("Cannot set headers after they are sent to the client"), "ERR_HTTP_HEADERS_SENT");
      this._headers.set(name.toLowerCase(), [name, value]);
      return this;
    }
    getHeader(name) { return (this._headers.get(String(name).toLowerCase()) || [])[1]; }
    hasHeader(name) { return this._headers.has(String(name).toLowerCase()); }
    removeHeader(name) { this._headers.delete(String(name).toLowerCase()); }
    getHeaderNames() { return [...this._headers.keys()]; }
    getRawHeaderNames() { return [...this._headers.values()].map(([name]) => name); }
    getHeaders() { return Object.fromEntries([...this._headers].map(([key, [, value]]) => [key, value])); }
    flushHeaders() {}
    addTrailers() {}
    setTimeout(ms, callback) {
      if (callback) this.once("timeout", callback);
      clearTimeout(this._timer);
      if (ms > 0) this._timer = setTimeout(() => this.emit("timeout"), ms);
      this.once("close", () => clearTimeout(this._timer));
      return this;
    }
    // Lines of the form "Name: value".
    _lines() { return [...this._headers.values()].flatMap(([name, value]) => [].concat(value).map(one => name + ": " + one)); }
  }
  class IncomingMessage extends Readable {
    constructor(socket) {
      super();
      Object.assign(this, { socket, connection: socket, headers: {}, rawHeaders: [], trailers: {}, rawTrailers: [], httpVersion: "1.1",
        httpVersionMajor: 1, httpVersionMinor: 1, url: "", method: null, statusCode: null, statusMessage: null, complete: false,
        aborted: false });
      this.once("end", () => { this.complete = true; });
    }
    // The lines after the first.
    _read_headers(lines) {
      for (const line of lines) {
        const at = line.indexOf(":");
        if (at < 1) continue;
        const name = line.slice(0, at), key = name.toLowerCase(), value = line.slice(at + 1).trim();
        this.rawHeaders.push(name, value);
        const before = this.headers[key];
        if (key === "set-cookie") (this.headers[key] = before || []).push(value);
        else if (before === undefined) this.headers[key] = value;
        // (Of these only the first counts.)
        else if (!/^(age|authorization|content-length|content-type|etag|expires|from|host|if-modified-since|if-unmodified-since|last-modified|location|max-forwards|proxy-authorization|referer|retry-after|server|user-agent)$/.test(key)) {
          this.headers[key] = before + (key === "cookie" ? "; " : ", ") + value;
        }
      }
    }
    setTimeout(ms, callback) { if (callback) this.once("timeout", callback); return this; }
  }
  class Agent extends EventEmitter {
    constructor(options) {
      super();
      this.options = Object.assign({ path: null }, options);
      Object.assign(this, { requests: {}, sockets: {}, freeSockets: {}, keepAliveMsecs: 1000, keepAlive: false, maxSockets: Infinity,
        maxFreeSockets: 256, maxTotalSockets: Infinity, totalSocketCount: 0, scheduling: "lifo", defaultPort: 80, protocol: "http:" }, options);
    }
    destroy() {}
    getName(o = {}) { return (o.host || "localhost") + ":" + (o.port || "") + ":" + (o.localAddress || ""); }
  }
  // The system's own program for it, which knows the system's certificates.
  const curl = () => windows ? (process.env.SystemRoot || "C:\\Windows") + "\\System32\\curl.exe" : "/usr/bin/curl";
  let noCurl = false;
  const quoted = text => '"' + String(text).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\r/g, "\\r").replace(/\n/g, "\\n") + '"';
  const FAILURES = {
    5: ["getaddrinfo", "ENOTFOUND"], 6: ["getaddrinfo", "ENOTFOUND"], 7: ["connect", "ECONNREFUSED"], 28: ["connect", "ETIMEDOUT"],
    35: ["write", "EPROTO"], 60: ["", "UNABLE_TO_VERIFY_LEAF_SIGNATURE", "unable to verify the first certificate"],
    51: ["", "ERR_TLS_CERT_ALTNAME_INVALID", "Hostname/IP does not match certificate's altnames"],
  };
  // The end of the headers in `bytes`, and how long what ends them is.
  function headersEnd(bytes) {
    const at = bytes.indexOf("\r\n\r\n");
    return at < 0 ? null : { at, next: at + 4 };
  }
  class ClientRequest extends Outgoing {
    constructor(url, options, protocol) {
      const parts = [];
      super({
        write: (chunk, encoding, next) => { parts.push(chunk); next(); },
        final: next => { this.finished = true; this._send(Buffer.concat(parts)); next(); },
      });
      const socket = Object.assign(new EventEmitter(), { encrypted: protocol === "https:", authorized: true, destroyed: false, remoteAddress: undefined });
      for (const name of ["setTimeout", "setNoDelay", "setKeepAlive", "ref", "unref", "destroy", "end"]) socket[name] = () => socket;
      Object.assign(this, { method: String(options.method || "GET").toUpperCase(), path: url.pathname + url.search, host: url.hostname,
        protocol, agent: options.agent || agents[protocol], aborted: false, reusedSocket: false, socket, connection: socket, res: null,
        _url: url, _options: options });
      for (const name in options.headers || {}) if (options.headers[name] !== undefined) this.setHeader(name, options.headers[name]);
      const auth = options.auth || (url.username ? decodeURIComponent(url.username) + ":" + decodeURIComponent(url.password) : null);
      if (auth && !this.hasHeader("authorization")) this.setHeader("Authorization", "Basic " + Buffer.from(auth).toString("base64"));
      if (options.timeout) this.setTimeout(options.timeout);
      if (options.signal) {
        const stop = () => this.destroy(coded(new Error("The operation was aborted"), "ABORT_ERR", { name: "AbortError" }));
        if (options.signal.aborted) queueMicrotask(stop);
        else options.signal.addEventListener("abort", stop, { once: true });
      }
      queueMicrotask(() => this.emit("socket", socket));
    }
    setNoDelay() {}
    setSocketKeepAlive() {}
    abort() {
      if (this.aborted) return;
      this.aborted = true;
      queueMicrotask(() => this.emit("abort"));
      this.destroy();
    }
    destroy(error) {
      if (this.destroyed) return this;
      if (this._child) this._child.kill("SIGKILL");
      if (this.res && !this.res.complete) {
        this.res.aborted = true;
        this.res.emit("aborted");
        this.res.destroy(error);
      } else if (!this.res && !error) error = coded(new Error("socket hang up"), "ECONNRESET");
      return Stream.prototype.destroy.call(this, error);
    }
    _send(body) {
      this.headersSent = true;
      if (this.destroyed) return;
      const url = new URL(this._url);
      url.username = url.password = "";
      if (noCurl) return this._fetch(url, body);
      // All of it through curl's input, where no other program sees it.
      const lines = ["silent", "include", "no-buffer", "http1.1", "globoff", "path-as-is", "suppress-connect-headers", "url = " + quoted(url.href)];
      if (this.method === "HEAD") lines.push("head");
      else lines.push("request = " + quoted(this.method));
      if (this._options.rejectUnauthorized === false) lines.push("insecure");
      // (Windows asks whether a certificate was taken back, and fails where it gets no answer. Node does not ask.)
      if (windows) lines.push("ssl-no-revoke");
      if (this._options.ca) lines.push("cacert = " + quoted(this._keep([].concat(this._options.ca).map(String).join("\n"))));
      const usual = { "user-agent": "User-Agent:", accept: "Accept:", expect: "Expect:", "content-type": "Content-Type:" };
      for (const name in usual) if (!this.hasHeader(name)) lines.push("header = " + quoted(usual[name]));
      // (curl takes no zeros and no long lines there.)
      if (body.length && body.length < 60000 && !body.includes(0)) lines.push("data-raw = " + quoted(body.toString("latin1")));
      else if (body.length) lines.push("data-binary = " + quoted("@" + this._keep(body)));
      else if (/^(POST|PUT|PATCH)$/.test(this.method) && !this.hasHeader("content-length")) this._headers.set("content-length", ["Content-Length", 0]);
      for (const line of this._lines()) {
        // (curl counts the bytes, and sends them as they are.)
        if (body.length && /^(content-length|transfer-encoding):/i.test(line)) continue;
        lines.push("header = " + quoted(/:\s*$/.test(line) ? line.replace(/:\s*$/, ";") : line));
      }
      const child = (this._child = spawn(curl(), ["-q", "-K", "-"]));
      let head = Buffer.alloc(0);
      child.once("error", () => {
        noCurl = true;
        this._drop();
        this._fetch(url, body);
      });
      child.stdin.on("error", () => {});
      child.stdin.end(lines.join("\n") + "\n", "latin1");
      child.stdout.on("data", chunk => {
        if (this.res) return void this.res.push(chunk);
        head = Buffer.concat([head, chunk]);
        for (let end; !this.res && (end = headersEnd(head));) {
          const about = head.toString("latin1", 0, end.at).split("\r\n");
          head = head.subarray(end.next);
          const first = /^HTTP\/[\d.]+ (\d+) ?(.*)$/.exec(about.shift());
          if (!first) continue;
          if (first[1][0] === "1" && first[1] !== "101") {
            if (first[1] === "100") this.emit("continue");
            continue;
          }
          this._answer(Number(first[1]), first[2], about);
        }
        if (this.res && head.length) this.res.push(head);
      });
      child.once("close", code => {
        this._drop();
        if (this.res) {
          if (code) this.res.destroy(coded(new Error("aborted"), "ECONNRESET"));
          else this.res.push(null);
        } else if (!this.destroyed) {
          const [syscall, name, text] = FAILURES[code] || ["", "ECONNRESET", "socket hang up"];
          const where = syscall === "getaddrinfo" ? url.hostname : url.host;
          return this.destroy(coded(new Error(text || syscall + " " + name + " " + where), name, { syscall, hostname: url.hostname }));
        }
        this.emit("close");
      });
    }
    _answer(status, message, lines) {
      const res = (this.res = new IncomingMessage(this.socket));
      Object.assign(res, { statusCode: status, statusMessage: message, req: this });
      res._read_headers(lines);
      clearTimeout(this._timer);
      if (!this.emit("response", res)) res.resume();
      return res;
    }
    // Where the system has no such program: what the page itself may read.
    _fetch(url, body) {
      const controller = new AbortController();
      this._child = { kill: () => controller.abort() };
      const headers = this.getHeaders();
      fetch(url, { method: this.method, headers, signal: controller.signal, body: body.length ? body : undefined, redirect: "manual" })
        .then(async response => {
          const lines = [...response.headers.entries()].map(([name, value]) => name + ": " + value);
          const res = this._answer(response.status, response.statusText, lines);
          res.push(Buffer.from(await response.arrayBuffer()));
          res.push(null);
          this.emit("close");
        }).catch(error => this.destroy(error));
    }
    // A file of its own for what curl reads from one.
    _keep(data) {
      this._folder = this._folder || fs.mkdtempSync(path.join(os.tmpdir(), "bae-http-"));
      const file = path.join(this._folder, String(this._files = (this._files || 0) + 1));
      fs.writeFileSync(file, data);
      return file;
    }
    _drop() {
      if (this._folder) fs.rmSync(this._folder, { recursive: true, force: true });
      this._folder = null;
    }
  }
  function requestWith(protocol) {
    return function (input, options, callback) {
      if (typeof options === "function") { callback = options; options = undefined; }
      let address;
      if (typeof input === "string") address = new URL(input);
      else if (input instanceof URL) address = input;
      else options = Object.assign({}, input, options);
      options = options || {};
      if (options.protocol && options.protocol !== protocol || address && address.protocol !== protocol) {
        throw coded(new TypeError('Protocol "' + (options.protocol || address.protocol) + '" not supported. Expected "' + protocol + '"'), "ERR_INVALID_PROTOCOL");
      }
      const target = new URL(address || protocol + "//localhost");
      const name = options.hostname || options.host;
      if (name) target.host = String(name).includes(":") && !String(name).startsWith("[") && net.isIPv6(name) ? "[" + name + "]" : name;
      const port = options.port || (options.agent && options.agent.defaultPort) || options.defaultPort;
      if (port) target.port = port;
      const asked = options.path === undefined ? null : new URL(options.path, target);
      const request = new ClientRequest(asked || target, options, protocol);
      if (callback) request.once("response", callback);
      return request;
    };
  }

  // A server on this computer (a browser comes back to it after a sign-in): one answer for
  // each connection.
  class ServerResponse extends Outgoing {
    constructor(req) {
      super({
        write: (chunk, encoding, next) => { this._head(); this._body(chunk); next(); },
        final: next => {
          this._head();
          if (this._chunked) this.socket.write("0\r\n\r\n");
          this.finished = true;
          this.socket.end();
          next();
        },
      });
      Object.assign(this, { req, socket: req.socket, connection: req.socket, statusCode: 200, statusMessage: undefined, sendDate: true });
      this.once("finish", () => this.emit("close"));
    }
    writeHead(status, message, headers) {
      if (typeof message !== "string") { headers = message; message = undefined; }
      this.statusCode = status;
      if (message) this.statusMessage = message;
      if (Array.isArray(headers)) for (let i = 0; i < headers.length; i += 2) this.setHeader(headers[i], headers[i + 1]);
      else for (const name in headers || {}) this.setHeader(name, headers[name]);
      return this;
    }
    writeContinue() { this.socket.write("HTTP/1.1 100 Continue\r\n\r\n"); }
    end(chunk, encoding, callback) {
      // All at once: then its length is known.
      if (!this.headersSent && !this.hasHeader("content-length") && !this.hasHeader("transfer-encoding") && typeof chunk !== "function") {
        const none = this.statusCode === 204 || this.statusCode === 304;
        if (!none) this.setHeader("Content-Length", chunk ? bytesOf(chunk, typeof encoding === "string" ? encoding : undefined).length : 0);
      }
      return Writable.prototype.end.call(this, chunk, encoding, callback);
    }
    flushHeaders() { this._head(); }
    _head() {
      if (this.headersSent) return;
      this._chunked = !this.hasHeader("content-length") && this.statusCode !== 204 && this.statusCode !== 304;
      if (this._chunked) this.setHeader("Transfer-Encoding", "chunked");
      if (this.sendDate && !this.hasHeader("date")) this.setHeader("Date", new Date().toUTCString());
      this.setHeader("Connection", "close");
      this.headersSent = true;
      const first = "HTTP/1.1 " + this.statusCode + " " + (this.statusMessage || STATUS_CODES[this.statusCode] || "unknown");
      this.socket.write([first].concat(this._lines()).join("\r\n") + "\r\n\r\n", "latin1");
    }
    _body(chunk) {
      if (!chunk.length || this.req.method === "HEAD") return;
      this.socket.write(this._chunked ? Buffer.concat([Buffer.from(chunk.length.toString(16) + "\r\n"), chunk, Buffer.from("\r\n")]) : chunk);
    }
  }
  function HttpServer(options, listener) {
    if (!(this instanceof HttpServer)) return new HttpServer(options, listener);
    if (typeof options === "function") listener = options;
    node.Server.call(this);
    Object.assign(this, { timeout: 0, keepAliveTimeout: 5000, headersTimeout: 60000, requestTimeout: 0, maxHeadersCount: null });
    if (listener) this.on("request", listener);
    this.on("connection", socket => {
      let head = Buffer.alloc(0), req = null, left = 0, chunked = null;
      const body = bytes => {
        if (chunked === null) {
          const part = bytes.subarray(0, left);
          left -= part.length;
          if (part.length) req.push(Buffer.from(part));
          if (!left) req.push(null), req = false;
          return;
        }
        chunked = Buffer.concat([chunked, bytes]);
        for (let at; req && (at = chunked.indexOf("\r\n")) >= 0;) {
          const size = parseInt(chunked.toString("latin1", 0, at), 16);
          if (chunked.length < at + 4 + size) return;
          if (!size) { req.push(null); req = false; }
          else req.push(Buffer.from(chunked.subarray(at + 2, at + 2 + size)));
          chunked = chunked.subarray(at + 4 + size);
        }
      };
      socket.on("data", chunk => {
        if (req) return body(chunk);
        if (req === false) return;
        head = Buffer.concat([head, chunk]);
        const end = headersEnd(head);
        if (!end) return;
        const lines = head.toString("latin1", 0, end.at).split("\r\n"), first = lines.shift().split(" ");
        req = new IncomingMessage(socket);
        Object.assign(req, { method: first[0], url: first[1] });
        req._read_headers(lines);
        left = Number(req.headers["content-length"]) || 0;
        if (/chunked/i.test(req.headers["transfer-encoding"] || "")) chunked = Buffer.alloc(0);
        const res = new ServerResponse(req);
        socket.once("close", () => { if (!res.finished) { req && (req.aborted = true); res.emit("close"); } });
        const event = req.headers.upgrade && this.listenerCount("upgrade") ? "upgrade" : "request";
        const message = req;
        if (event === "upgrade") req = false;
        else body(head.subarray(end.next));
        this.emit(event, message, event === "upgrade" ? socket : res, head.subarray(end.next));
      });
      socket.on("error", error => { if (!this.emit("clientError", error, socket)) socket.destroy(); });
    });
  }
  Object.setPrototypeOf(HttpServer.prototype, node.Server.prototype);
  HttpServer.prototype.setTimeout = function () { return this; };
  HttpServer.prototype.closeAllConnections = HttpServer.prototype.closeIdleConnections = function () {};

  class HttpsAgent extends Agent {
    constructor(options) { super(Object.assign({ defaultPort: 443, protocol: "https:" }, options)); }
  }
  const agents = { "http:": new Agent(), "https:": new HttpsAgent() };
  const module = (protocol, more) => {
    const request = requestWith(protocol);
    return core(protocol.slice(0, -1), Object.assign({ request, get: (...args) => request(...args).end(), globalAgent: agents[protocol] }, more));
  };
  builtins.http = module("http:", { Agent, METHODS, STATUS_CODES, ClientRequest, IncomingMessage, OutgoingMessage: Outgoing, ServerResponse,
    Server: HttpServer, createServer: HttpServer, validateHeaderName, validateHeaderValue, maxHeaderSize: 16384 });
  builtins.https = module("https:", { Agent: HttpsAgent });

  // ---- util ----

  const tag = value => Object.prototype.toString.call(value).slice(8, -1);
  const tagged = (...tags) => value => value !== null && (typeof value === "object" || typeof value === "function") && tags.includes(tag(value));
  const boxed = named("Number String Boolean BigInt Symbol");
  Object.assign(util.types, {
    isExternal: () => false, isProxy: () => false, isModuleNamespaceObject: tagged("Module"),
    isArgumentsObject: tagged("Arguments"), isBoxedPrimitive: tagged(...boxed), isNativeError: value => value instanceof Error,
    isAsyncFunction: tagged("AsyncFunction", "AsyncGeneratorFunction"), isGeneratorFunction: tagged("GeneratorFunction", "AsyncGeneratorFunction"),
    isGeneratorObject: tagged("Generator", "AsyncGenerator"), isMapIterator: tagged("Map Iterator"), isSetIterator: tagged("Set Iterator"),
    isAnyArrayBuffer: tagged("ArrayBuffer", "SharedArrayBuffer"), isArrayBufferView: value => ArrayBuffer.isView(value),
    isKeyObject: value => value instanceof KeyObject, isCryptoKey: tagged("CryptoKey"),
  });
  for (const name of boxed) util.types["is" + name + "Object"] = tagged(name);
  for (const name of named("Map Set WeakMap WeakSet DataView SharedArrayBuffer Uint8ClampedArray Uint16Array Uint32Array Int8Array " +
    "Int16Array Int32Array Float32Array Float64Array BigInt64Array BigUint64Array")) util.types["is" + name] = tagged(name);
  const debuglog = set => {
    const wanted = named(String(process.env.NODE_DEBUG || "").toUpperCase().replace(/,/g, " ")).includes(String(set).toUpperCase());
    return Object.assign((...args) => { if (wanted) console.error(set.toUpperCase() + " " + BAE.pid + ": " + util.format(...args)); }, { enabled: wanted });
  };
  Object.assign(util, {
    debuglog, debug: debuglog, formatWithOptions: (options, ...args) => util.format(...args), log: (...args) => console.log(util.format(...args)),
    getSystemErrorName: number => Object.keys(node.errno).find(name => node.errno[name] === number),
    getSystemErrorMap: () => new Map(Object.keys(node.errno).map(name => [node.errno[name], [name, name]])),
    stripVTControlCharacters: text => String(text).replace(/[\u001B\u009B][[\]()#;?]*(?:(?:(?:;[-\w/#&.:=?%@~]+)*)?\u0007|(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-ntqry=><~])/g, ""),
    toUSVString: text => String(text).replace(/[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/g, "\ufffd"),
  });
  builtins.sys = util;

  // ---- events ----

  const errorMonitor = Symbol("events.errorMonitor"), emit = EventEmitter.prototype.emit;
  EventEmitter.prototype.emit = function (type, ...args) {
    if (type === "error" && this._events && this._events[errorMonitor]) emit.call(this, errorMonitor, ...args);
    return emit.call(this, type, ...args);
  };
  Object.assign(EventEmitter, {
    kMaxEventTargetListeners: Symbol("events.maxEventTargetListeners"), kMaxEventTargetListenersWarned: Symbol("events.maxEventTargetListenersWarned"),
    errorMonitor, captureRejectionSymbol: Symbol.for("nodejs.rejection"), captureRejections: false, usingDomains: false, init() {},
    listenerCount: (emitter, type) => emitter.listenerCount(type),
    getEventListeners: (emitter, type) => emitter.listeners ? emitter.listeners(type) : [],
    setMaxListeners() {},
    EventEmitterAsyncResource: class EventEmitterAsyncResource extends EventEmitter {},
    on: async function* (emitter, type, options) {
      const seen = [];
      let wake = () => {}, error;
      const add = (...args) => { seen.push(args); wake(); }, fail = reason => { error = reason; wake(); };
      const stop = options && options.signal, aborted = () => fail(coded(new Error("The operation was aborted"), "ABORT_ERR", { name: "AbortError" }));
      emitter.on(type, add);
      if (type !== "error") emitter.on("error", fail);
      if (stop) stop.addEventListener("abort", aborted);
      try {
        while (true) {
          while (seen.length) yield seen.shift();
          if (error) throw error;
          await new Promise(resolve => { wake = resolve; });
        }
      } finally {
        emitter.off(type, add).off("error", fail);
        if (stop) stop.removeEventListener("abort", aborted);
      }
    },
  });

  // ---- buffer ----

  const sized = (little, signed) => ({
    read(offset, bytes) {
      let value = 0n;
      for (let i = 0; i < bytes; i++) value = (value << 8n) | BigInt(this[offset + (little ? bytes - 1 - i : i)]);
      return Number(signed ? BigInt.asIntN(bytes * 8, value) : value);
    },
    write(value, offset, bytes) {
      let rest = BigInt.asUintN(bytes * 8, BigInt(Math.trunc(value)));
      for (let i = 0; i < bytes; i++, rest >>= 8n) this[offset + (little ? i : bytes - 1 - i)] = Number(rest & 0xffn);
      return offset + bytes;
    },
  });
  const pieces = {};
  for (const [end, little] of [["LE", true], ["BE", false]]) for (const [kind, signed] of [["UInt", false], ["Uint", false], ["Int", true]]) {
    const both = sized(little, signed);
    pieces["read" + kind + end] = both.read;
    pieces["write" + kind + end] = both.write;
  }
  for (const encoding of named("ascii base64 base64url latin1 hex ucs2 utf8")) {
    pieces[encoding + "Slice"] = function (start, end) { return this.toString(encoding, start, end); };
    pieces[encoding + "Write"] = function (text, offset, length) { return this.write(text, offset || 0, length, encoding); };
  }
  for (const bytes of [2, 4, 8]) pieces["swap" + bytes * 8] = function () {
    if (this.length % bytes) throw coded(new RangeError("Buffer size must be a multiple of " + bytes * 8 + "-bits"), "ERR_INVALID_BUFFER_SIZE");
    for (let i = 0; i < this.length; i += bytes) this.subarray(i, i + bytes).reverse();
    return this;
  };
  Object.assign(pieces, {
    lastIndexOf(value, offset, encoding) {
      if (typeof offset === "string") { encoding = offset; offset = undefined; }
      if (typeof value === "number") return Uint8Array.prototype.lastIndexOf.call(this, value & 0xff, offset === undefined ? this.length - 1 : offset);
      const wanted = bytesOf(value, encoding);
      let at = Math.min(this.length - wanted.length, offset === undefined ? Infinity : offset < 0 ? this.length + offset : offset);
      for (; at >= 0; at--) if (wanted.every((b, i) => this[at + i] === b)) return at;
      return -1;
    },
    inspect() { return util.inspect(this); },
    toLocaleString(...args) { return this.toString(...args); },
  });
  for (const name in pieces) Object.defineProperty(Buffer.prototype, name, { value: pieces[name], writable: true, configurable: true });
  for (const [name, of] of [["parent", b => b.buffer], ["offset", b => b.byteOffset]]) {
    Object.defineProperty(Buffer.prototype, name, { get() { return of(this); }, configurable: true });
  }
  Object.assign(builtins.buffer, {
    Blob: window.Blob, atob: text => window.atob(text), btoa: text => window.btoa(text), kStringMaxLength: 536870888, INSPECT_MAX_BYTES: 50,
    SlowBuffer: size => Buffer.alloc(size), transcode: (source, from, to) => Buffer.from(Buffer.from(source).toString(from), to),
    resolveObjectURL: () => undefined,
  });
  builtins.buffer.constants.MAX_STRING_LENGTH = 536870888;

  // ---- url, timers, assert, and the small ones ----

  url.Url = class Url {
    parse(text, query) { return Object.assign(this, url.parse(text, query)); }
    format() { return url.format(this); }
    resolve(to) { return url.resolve(this.format(), to); }
    resolveObject(to) { return url.parse(this.resolve(to)); }
    parseHost() {}
  };
  const domain = text => { try { return new URL("http://" + text).hostname; } catch (error) { return ""; } };
  Object.assign(url, {
    resolveObject: (from, to) => url.parse(url.resolve(from, to)), domainToASCII: domain,
    domainToUnicode: text => domain(text).split(".").map(part => part.startsWith("xn--") ? punycode.decode(part.slice(4)) : part).join("."),
    urlToHttpOptions(address) {
      const options = { protocol: address.protocol, hostname: address.hostname.replace(/^\[|\]$/g, ""), hash: address.hash, search: address.search,
        pathname: address.pathname, path: address.pathname + address.search, href: address.href };
      if (address.port !== "") options.port = Number(address.port);
      if (address.username || address.password) options.auth = decodeURIComponent(address.username) + ":" + decodeURIComponent(address.password);
      return options;
    },
  });
  builtins.querystring.unescapeBuffer = text => {
    const bytes = [];
    for (let i = 0; i < text.length; i++) {
      const hex = text[i] === "%" ? parseInt(text.substr(i + 1, 2), 16) : NaN;
      if (isNaN(hex)) bytes.push(text.charCodeAt(i) & 0xff);
      else bytes.push(hex), i += 2;
    }
    return Buffer.from(bytes);
  };

  // RFC 3492.
  const digit = d => d + 22 + 75 * (d < 26);
  function adapt(delta, points, first) {
    let k = 0;
    delta = first ? Math.floor(delta / 700) : delta >> 1;
    for (delta += Math.floor(delta / points); delta > 455; k += 36) delta = Math.floor(delta / 35);
    return Math.floor(k + 36 * delta / (delta + 38));
  }
  const limit = (k, bias) => k <= bias ? 1 : k >= bias + 26 ? 26 : k - bias;
  const punycode = {
    version: "2.1.0",
    ucs2: { decode: text => Array.from(text, c => c.codePointAt(0)), encode: points => String.fromCodePoint(...points) },
    decode(text) {
      const at = text.lastIndexOf("-"), out = at > 0 ? Array.from(text.slice(0, at), c => c.charCodeAt(0)) : [];
      let n = 128, i = 0, bias = 72;
      for (let next = at > 0 ? at + 1 : 0; next < text.length;) {
        const before = i;
        for (let w = 1, k = 36; ; k += 36) {
          const c = text.charCodeAt(next++), d = c < 58 ? c - 22 : (c | 32) - 97;
          if (!(d >= 0 && d < 36)) throw new RangeError("Invalid input");
          i += d * w;
          if (d < limit(k, bias)) break;
          w *= 36 - limit(k, bias);
        }
        bias = adapt(i - before, out.length + 1, before === 0);
        n += Math.floor(i / (out.length + 1));
        i %= out.length + 1;
        out.splice(i++, 0, n);
      }
      return String.fromCodePoint(...out);
    },
    encode(text) {
      const points = Array.from(text, c => c.codePointAt(0)), plain = points.filter(c => c < 128);
      let out = String.fromCharCode(...plain) + (plain.length ? "-" : ""), n = 128, delta = 0, bias = 72, done = plain.length;
      while (done < points.length) {
        const m = Math.min(...points.filter(c => c >= n));
        delta += (m - n) * (done + 1);
        n = m;
        for (const c of points) {
          if (c < n) delta++;
          if (c !== n) continue;
          let q = delta;
          for (let k = 36; ; k += 36) {
            const t = limit(k, bias);
            if (q < t) break;
            out += String.fromCharCode(digit(t + (q - t) % (36 - t)));
            q = Math.floor((q - t) / (36 - t));
          }
          out += String.fromCharCode(digit(q));
          bias = adapt(delta, done + 1, done === plain.length);
          delta = 0;
          done++;
        }
        delta++;
        n++;
      }
      return out;
    },
  };
  const labels = (text, change) => {
    const at = text.lastIndexOf("@") + 1;
    return text.slice(0, at) + text.slice(at).split(/[.\u3002\uff0e\uff61]/).map(change).join(".");
  };
  punycode.toASCII = text => labels(text, part => /[^\0-\x7e]/.test(part) ? "xn--" + punycode.encode(part) : part);
  punycode.toUnicode = text => labels(text, part => part.startsWith("xn--") ? punycode.decode(part.slice(4).toLowerCase()) : part);
  builtins.punycode = punycode;

  Object.assign(timers, { active() {}, enroll() {}, unenroll() {}, promises: builtins["timers/promises"] });
  Object.assign(builtins["timers/promises"], {
    setInterval: async function* (delay, value) {
      while (true) { await new Promise(resolve => setTimeout(resolve, delay)); yield value; }
    },
    scheduler: { wait: delay => new Promise(resolve => setTimeout(resolve, delay)), yield: () => new Promise(resolve => setTimeout(resolve, 0)) },
  });
  Object.assign(assert, {
    ifError(value) {
      if (value === null || value === undefined) return;
      const message = "ifError got unwanted exception: " + (value instanceof Error ? value.message : util.inspect(value));
      throw new assert.AssertionError({ message, actual: value, expected: null, operator: "ifError" });
    },
    doesNotMatch(text, regexp, message) { assert(!regexp.test(text), message || "The input was expected to not match the regular expression " + regexp); },
    async doesNotReject(promise, message) {
      try { await (typeof promise === "function" ? promise() : promise); }
      catch (error) { assert.doesNotThrow(() => { throw error; }, typeof message === "string" ? message : undefined); }
    },
  });
  lacks("assert", assert, "CallTracker");

  // The page waits for nobody who writes to a terminal.
  const toTerminal = (...args) => { const callback = args.pop(); if (typeof callback === "function") queueMicrotask(callback); return true; };
  Object.assign(builtins.readline, { clearLine: toTerminal, clearScreenDown: toTerminal, cursorTo: toTerminal, moveCursor: toTerminal,
    emitKeypressEvents() {}, promises: builtins["readline/promises"] });
  const createInterface = builtins.readline.createInterface;
  builtins.readline.Interface = builtins.readline.createInterface = function (input, output) {
    const lines = createInterface(input, output), from = input.input || input, to = input.input ? input.output : output;
    let prompt = input.prompt === undefined ? "> " : input.prompt;
    return Object.assign(lines, {
      terminal: false, line: "", cursor: 0,
      setPrompt(text) { prompt = text; }, getPrompt: () => prompt, prompt() { if (to) to.write(prompt); },
      pause() { from.pause(); lines.emit("pause"); return lines; }, resume() { from.resume(); lines.emit("resume"); return lines; },
      write(text) { if (text) from.emit("data", text); }, clearLine() {}, getCursorPos: () => ({ rows: 0, cols: 0 }),
      [Symbol.asyncIterator]: async function* () {
        const seen = [];
        let wake = () => {};
        lines.on("line", line => { seen.push(line); wake(); }).on("close", () => wake());
        while (true) {
          while (seen.length) yield seen.shift();
          if (lines.closed) return;
          await new Promise(resolve => { wake = resolve; });
        }
      },
    });
  };
  // Names of computers: the system says their addresses, and no more.
  const resolve = family => (name, options, callback) => {
    if (typeof options === "function") callback = options;
    node.lookup(name, { all: true, family }, (error, found) => {
      if (error) callback(Object.assign(error, { syscall: "query" + (family === 6 ? "Aaaa" : "A"), hostname: name }));
      else callback(null, found.map(a => a.address));
    });
  };
  Object.assign(dns, { resolve: resolve(4), resolve4: resolve(4), resolve6: resolve(6), getServers: () => [], setServers() {}, setDefaultResultOrder() {},
    ADDRCONFIG: 1024, V4MAPPED: 2048, ALL: 256, NODATA: "ENODATA", NOTFOUND: "ENOTFOUND", TIMEOUT: "ETIMEOUT", CONNREFUSED: "ECONNREFUSED" });
  Object.assign(dns.promises, { resolve: util.promisify(dns.resolve), resolve4: util.promisify(dns.resolve4), resolve6: util.promisify(dns.resolve6),
    getServers: () => [], setServers() {}, setDefaultResultOrder() {} });
  net.Stream = net.Socket;
  // (A page that goes away takes them with it: nothing is held open for them.)
  const itself = { ref() { return this; }, unref() { return this; } };
  Object.assign(net.Server.prototype, itself, { getConnections(callback) { queueMicrotask(() => callback(null, 0)); } });
  Object.assign(net.Socket.prototype, itself, {
    setKeepAlive() { return this; },
    setTimeout(ms, callback) {
      if (callback) this.once("timeout", callback);
      clearTimeout(this._timer);
      this.timeout = ms;
      if (!(ms > 0)) return this;
      const again = () => { clearTimeout(this._timer); this._timer = setTimeout(() => this.emit("timeout"), ms); };
      again();
      if (!this._timed) {
        this._timed = true;
        const push = this.push;
        this.push = (...args) => { if (this.timeout > 0) again(); return push.apply(this, args); };
        this.once("close", () => clearTimeout(this._timer));
      }
      return this;
    },
  });

  // What a callback leaves behind for the next is kept while it runs, not across a wait.
  class AsyncResource {
    constructor(type) { this.type = type; }
    runInAsyncScope(fn, self, ...args) { return fn.apply(self, args); }
    emitDestroy() { return this; }
    asyncId() { return 1; }
    triggerAsyncId() { return 0; }
    bind(fn) { return fn.bind(null); }
    static bind(fn) { return fn; }
  }
  class AsyncLocalStorage {
    run(store, fn, ...args) {
      const before = this._store;
      this._store = store;
      try { return fn(...args); } finally { this._store = before; }
    }
    exit(fn, ...args) { return this.run(undefined, fn, ...args); }
    getStore() { return this._store; }
    enterWith(store) { this._store = store; }
    disable() { this._store = undefined; }
  }
  Object.assign(builtins.async_hooks, { AsyncResource, AsyncLocalStorage, executionAsyncId: () => 1, triggerAsyncId: () => 0,
    executionAsyncResource: () => ({}), createHook: () => { const hook = { enable: () => hook, disable: () => hook }; return hook; } });

  // Scripts in a context of their own see its names, and leave theirs in it.
  const run = (code, context) => {
    const scope = new Proxy(context, { has: (target, key) => key !== "$code" && typeof key === "string" && (key in target || !(key in window)),
      get: (target, key) => key === Symbol.unscopables ? undefined : target[key], set: (target, key, value) => { target[key] = value; return true; } });
    return new Function("$context", "$code", "with ($context) { return eval($code); }").call(context, scope, String(code));
  };
  const contexts = new WeakSet();
  const createContext = (context = {}) => { contexts.add(context); return context; };
  Object.assign(node.Script.prototype, {
    runInContext(context) { return run(this.code, context); },
    runInNewContext(context) { return run(this.code, createContext(context)); },
    createCachedData: () => Buffer.alloc(0),
  });
  Object.assign(builtins.vm, { createContext, isContext: context => contexts.has(context), runInContext: run,
    runInNewContext: (code, context) => run(code, createContext(context)),
    compileFunction: (code, names = []) => new Function(...names, code) });

  // Copies of values, for those who save them.
  Object.assign(builtins.v8, { serialize: value => Buffer.from(JSON.stringify(value)), deserialize: bytes => JSON.parse(Buffer.from(bytes).toString()),
    setFlagsFromString() {}, cachedDataVersionTag: () => 0, getHeapSpaceStatistics: () => [] });

  builtins.constants = Object.assign({}, os.constants.dlopen, errnos, os.constants.priority, signals, fs.constants, crypto.constants);
  Object.assign(builtins.zlib.constants, { Z_NEED_DICT: 2, Z_ERRNO: -1, Z_STREAM_ERROR: -2, Z_MEM_ERROR: -4, Z_BUF_ERROR: -5,
    Z_VERSION_ERROR: -6, Z_FILTERED: 1, Z_HUFFMAN_ONLY: 2, Z_RLE: 3, Z_FIXED: 4, ZLIB_VERNUM: 4784, DEFLATE: 1, INFLATE: 2, GZIP: 3,
    GUNZIP: 4, DEFLATERAW: 5, INFLATERAW: 6, UNZIP: 7, Z_MIN_WINDOWBITS: 8, Z_MAX_WINDOWBITS: 15, Z_DEFAULT_WINDOWBITS: 15, Z_MIN_CHUNK: 64,
    Z_MAX_CHUNK: Infinity, Z_DEFAULT_CHUNK: 16384, Z_MIN_MEMLEVEL: 1, Z_MAX_MEMLEVEL: 9, Z_DEFAULT_MEMLEVEL: 8, Z_MIN_LEVEL: -1,
    Z_MAX_LEVEL: 9, Z_DEFAULT_LEVEL: -1 });
  Object.assign(builtins.zlib, builtins.zlib.constants);
  Object.assign(Stream, {
    destroy: (stream, error) => stream.destroy(error), isReadable: stream => !!stream.readable && !stream.destroyed,
    isErrored: () => false, isDisturbed: stream => !!stream.readableEnded,
    addAbortSignal(signal, stream) {
      signal.addEventListener("abort", () => stream.destroy(coded(new Error("The operation was aborted"), "ABORT_ERR", { name: "AbortError" })));
      return stream;
    },
  });
  lacks("stream", Stream, "compose");
  // As those of a list, one after the other as they come.
  const changed = {
    map: async function* (from, fn) { for await (const one of from) yield await fn(one, {}); },
    filter: async function* (from, fn) { for await (const one of from) if (await fn(one, {})) yield one; },
    flatMap: async function* (from, fn) { for await (const one of from) yield* await fn(one, {}); },
    take: async function* (from, n) { if (n > 0) for await (const one of from) { yield one; if (!--n) return; } },
    drop: async function* (from, n) { for await (const one of from) if (n-- <= 0) yield one; },
    asIndexedPairs: async function* (from) { let i = 0; for await (const one of from) yield [i++, one]; },
  };
  for (const name in changed) Readable.prototype[name] = function (what) {
    const out = new Readable({ objectMode: true }), from = changed[name](this, what);
    let busy = false;
    out._read = async () => {
      if (busy) return;
      busy = true;
      try {
        for await (const one of from) out.push(one);
        out.push(null);
      } catch (error) { out.destroy(error); }
    };
    return out;
  };
  Object.assign(Readable.prototype, {
    iterator() { return this[Symbol.asyncIterator](); },
    async toArray() { const all = []; for await (const one of this) all.push(one); return all; },
    async forEach(fn) { for await (const one of this) await fn(one, {}); },
    async some(fn) { for await (const one of this) if (await fn(one, {})) return true; return false; },
    async every(fn) { for await (const one of this) if (!(await fn(one, {}))) return false; return true; },
    async find(fn) { for await (const one of this) if (await fn(one, {})) return one; return undefined; },
    async reduce(fn, value) {
      let first = arguments.length < 2;
      for await (const one of this) { value = first ? one : await fn(value, one, {}); first = false; }
      return value;
    },
    // A stream of the old kind, which only tells what comes.
    wrap(old) {
      old.on("data", chunk => this.push(chunk)).on("end", () => this.push(null)).on("error", error => this.destroy(error));
      this._read = () => { if (old.resume) old.resume(); };
      return this;
    },
  });

  // ---- module ----

  const { Module } = node;
  Module.prototype.load = function () {};
  Object.assign(builtins.module, {
    globalPaths: [], wrapper: ["(function (exports, require, module, __filename, __dirname) { ", "\n});"],
    wrap: code => builtins.module.wrapper[0] + code + builtins.module.wrapper[1],
    syncBuiltinESMExports() {}, runMain() {}, findSourceMap: () => undefined,
  });
  lacks("module", builtins.module, "SourceMap");
  builtins.module.builtinModules = Object.keys(builtins).sort();
})(BAE_CONSTANTS);
