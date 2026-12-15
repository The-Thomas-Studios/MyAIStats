#!/usr/bin/env node
// Prints the text a PNG carries (tEXt, zTXt and iTXt chunks; keyword and value) so
// check-public.sh can scan image metadata without scanning compressed pixel data, whose random
// bytes produce false hits. Reads the PNG from stdin. A file that is not a PNG is printed as is.
import { inflateSync } from "node:zlib";

const chunks = [];
for await (const c of process.stdin) chunks.push(c);
const buf = Buffer.concat(chunks);
const SIG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
if (buf.length < 8 || !buf.subarray(0, 8).equals(SIG)) {
  process.stdout.write(buf);
  process.exit(0);
}
const out = [];
const inflate = (b) => {
  try {
    return inflateSync(b).toString("utf8");
  } catch {
    return b.toString("latin1");
  }
};
for (let i = 8; i + 8 <= buf.length; ) {
  const len = buf.readUInt32BE(i);
  const type = buf.toString("latin1", i + 4, i + 8);
  const data = buf.subarray(i + 8, Math.min(i + 8 + len, buf.length));
  if (type === "tEXt") {
    out.push(data.toString("latin1").replace("\0", ": "));
  } else if (type === "zTXt") {
    const k = data.indexOf(0);
    out.push(`${data.toString("latin1", 0, k)}: ${inflate(data.subarray(k + 2))}`);
  } else if (type === "iTXt") {
    const k = data.indexOf(0);
    const compressed = data[k + 1] === 1;
    let p = k + 3;
    p = data.indexOf(0, p) + 1; // language tag
    p = data.indexOf(0, p) + 1; // translated keyword
    const text = data.subarray(p);
    out.push(`${data.toString("latin1", 0, k)}: ${compressed ? inflate(text) : text.toString("utf8")}`);
  } else if (type === "eXIf") {
    out.push(data.toString("latin1"));
  }
  if (type === "IEND") break;
  i += 12 + len;
}
process.stdout.write(out.join("\n"));
