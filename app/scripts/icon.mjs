// Strata's icon: a clamp squeezing a stack of layers. Original artwork.
import { writeFileSync } from "node:fs";
import { deflateSync, crc32 } from "node:zlib";

const N = 1024;
const raw = Buffer.alloc((N * 4 + 1) * N);

/** Rounded box with a top-to-bottom gradient and a dark outline. */
function box(x0, y0, x1, y1, radius, top, bottom, edge = 16) {
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const dx = Math.max(x0 + radius - x, x - (x1 - 1 - radius), 0);
      const dy = Math.max(y0 + radius - y, y - (y1 - 1 - radius), 0);
      if (Math.hypot(dx, dy) > radius) continue;
      const rim = x < x0 + edge || x >= x1 - edge || y < y0 + edge || y >= y1 - edge || Math.hypot(dx, dy) > radius - edge;
      const t = (y - y0) / (y1 - y0);
      const colour = top.map((c, i) => Math.round((c + (bottom[i] - c) * t) * (rim ? 0.55 : 1)));
      raw.set([...colour, 255], y * (N * 4 + 1) + 1 + x * 4);
    }
  }
}

const steel = [[205, 212, 222], [112, 122, 140]];
// the stack
box(90, 330, 730, 490, 34, [238, 98, 84], [170, 40, 40]);
box(130, 482, 770, 642, 34, [104, 196, 112], [34, 122, 62]);
box(90, 634, 730, 794, 34, [96, 156, 232], [30, 80, 170]);
for (const y of [380, 532, 684]) box(180, y, 560, y + 44, 20, [255, 250, 230], [225, 214, 180], 8);
// the clamp: spine, arms, screw and handle
box(820, 90, 950, 940, 46, ...steel);
box(330, 90, 950, 210, 46, ...steel);
box(200, 786, 950, 940, 46, ...steel);
box(385, 190, 475, 300, 16, ...steel);
box(280, 272, 580, 338, 24, ...steel);
box(392, 30, 468, 110, 14, ...steel);
box(280, 14, 580, 76, 30, [250, 196, 80], [200, 130, 30]);

const chunk = (type, data) => {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), out.length - 4);
  return out;
};
const head = Buffer.alloc(13);
head.writeUInt32BE(N, 0);
head.writeUInt32BE(N, 4);
head.set([8, 6, 0, 0, 0], 8);
writeFileSync("icon-source.png", Buffer.concat([
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
  chunk("IHDR", head),
  chunk("IDAT", deflateSync(raw, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]));
