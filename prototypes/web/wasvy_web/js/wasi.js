// The WASI that mods import (preview 2), mostly for the standard library of their language. As
// wasvy gives it to them natively, there are no arguments, environment variables or files. Other
// than natively, there is no input and no network: a browser has none to give.
//
// Mods are called synchronously, and so is everything here. Functions fail as WIT says by
// throwing the error, and return `undefined` for `none`.

const denied = () => {
  throw "access-denied";
};

/** Ready once `performance.now()` is past `at`. Only clocks take time here. */
class Pollable {
  constructor(at = 0) {
    this.at = at;
  }
  ready() {
    return performance.now() >= this.at;
  }
  block() {
    // As natively, the game stands still meanwhile. The main thread cannot wait in another way.
    while (!this.ready());
  }
}

/** What a mod gives back to ask for an address, which is then denied. */
class Network {}

class IoError {
  toDebugString() {
    return "error";
  }
}

/** Always at its end. */
class InputStream {
  read() {
    throw { tag: "closed" };
  }
  blockingRead() {
    return this.read();
  }
  skip() {
    return this.read();
  }
  blockingSkip() {
    return this.read();
  }
  subscribe() {
    return new Pollable();
  }
}

/** Writes to the console, which only takes whole lines: flushing has to wait for the end of one. */
class OutputStream {
  constructor(log) {
    this.log = log;
    this.line = "";
    this.decoder = new TextDecoder();
  }
  checkWrite() {
    return 1n << 20n;
  }
  write(data) {
    const lines = (this.line + this.decoder.decode(data, { stream: true })).split("\n");
    this.line = lines.pop();
    for (const line of lines) this.log(line);
  }
  /** Writes what is left once the mod returns. */
  end() {
    const line = this.line + this.decoder.decode();
    this.line = "";
    if (line !== "") this.log(line);
  }
  blockingWriteAndFlush(data) {
    this.write(data);
  }
  flush() {}
  blockingFlush() {}
  writeZeroes(length) {
    this.write(new Uint8Array(Number(length)));
  }
  blockingWriteZeroesAndFlush(length) {
    this.writeZeroes(length);
  }
  splice(from, length) {
    const data = from.read(length);
    this.write(data);
    return BigInt(data.length);
  }
  blockingSplice(from, length) {
    return this.splice(from, length);
  }
  subscribe() {
    return new Pollable();
  }
}

const stdout = new OutputStream((line) => console.log(line));
const stderr = new OutputStream((line) => console.error(line));

/** To be called when a mod returns: writes what it left without the end of a line. */
export function flush() {
  stdout.end();
  stderr.end();
}

function exit(status) {
  throw new Error(`the mod exited with status ${status}`);
}

/** Nanoseconds, of a clock that does not go back. */
function now() {
  return BigInt(Math.round(performance.now() * 1e6));
}

function after(nanoseconds) {
  return new Pollable(performance.now() + Number(nanoseconds) / 1e6);
}

function randomBytes(length) {
  const data = new Uint8Array(Number(length));
  // No more at once.
  const MAX = 65536;
  for (let at = 0; at < data.length; at += MAX) crypto.getRandomValues(data.subarray(at, at + MAX));
  return data;
}

function randomU64() {
  return crypto.getRandomValues(new BigUint64Array(1))[0];
}

export const wasi = {
  "wasi:cli/environment": {
    getArguments: () => [],
    getEnvironment: () => [],
    initialCwd: () => undefined,
  },
  "wasi:cli/exit": {
    exit: (result) => exit(result.tag === "ok" ? 0 : 1),
    exitWithCode: exit,
  },
  "wasi:cli/stdin": { getStdin: () => new InputStream() },
  "wasi:cli/stdout": { getStdout: () => stdout },
  "wasi:cli/stderr": { getStderr: () => stderr },
  "wasi:cli/terminal-input": { TerminalInput: class {} },
  "wasi:cli/terminal-output": { TerminalOutput: class {} },
  "wasi:cli/terminal-stdin": { getTerminalStdin: () => undefined },
  "wasi:cli/terminal-stdout": { getTerminalStdout: () => undefined },
  "wasi:cli/terminal-stderr": { getTerminalStderr: () => undefined },

  "wasi:clocks/monotonic-clock": {
    now,
    resolution: () => 1_000_000n,
    subscribeDuration: after,
    subscribeInstant: (instant) => after(instant - now()),
  },
  "wasi:clocks/wall-clock": {
    now: () => {
      const milliseconds = Date.now();
      return {
        seconds: BigInt(Math.floor(milliseconds / 1000)),
        nanoseconds: (milliseconds % 1000) * 1_000_000,
      };
    },
    resolution: () => ({ seconds: 0n, nanoseconds: 1_000_000 }),
  },

  "wasi:io/error": { Error: IoError },
  "wasi:io/poll": {
    Pollable,
    poll: (pollables) => {
      if (pollables.length === 0) throw new Error("nothing to wait for");
      new Pollable(Math.min(...pollables.map(({ at }) => at))).block();
      return Uint32Array.from(pollables.keys()).filter((i) => pollables[i].ready());
    },
  },
  "wasi:io/streams": { InputStream, OutputStream },

  "wasi:random/random": { getRandomBytes: randomBytes, getRandomU64: randomU64 },
  "wasi:random/insecure": {
    getInsecureRandomBytes: randomBytes,
    getInsecureRandomU64: randomU64,
  },
  "wasi:random/insecure-seed": { insecureSeed: () => [randomU64(), randomU64()] },

  // No directory to start from, so a mod never has one of these.
  "wasi:filesystem/preopens": { getDirectories: () => [] },
  "wasi:filesystem/types": {
    Descriptor: class {},
    DirectoryEntryStream: class {},
    filesystemErrorCode: () => undefined,
  },

  "wasi:sockets/network": { Network, networkErrorCode: () => undefined },
  "wasi:sockets/instance-network": { instanceNetwork: () => new Network() },
  "wasi:sockets/ip-name-lookup": {
    ResolveAddressStream: class {},
    resolveAddresses: denied,
  },
  "wasi:sockets/tcp": { TcpSocket: class {} },
  "wasi:sockets/tcp-create-socket": { createTcpSocket: denied },
  "wasi:sockets/udp": {
    UdpSocket: class {},
    IncomingDatagramStream: class {},
    OutgoingDatagramStream: class {},
  },
  "wasi:sockets/udp-create-socket": { createUdpSocket: denied },
};
