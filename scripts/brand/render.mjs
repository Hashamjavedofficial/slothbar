// Reads a JSON job list on stdin: [{svg, png, width}] and writes each PNG.
import { Resvg } from '@resvg/resvg-js';
import fs from 'node:fs';
for (const job of JSON.parse(fs.readFileSync(0, 'utf8'))) {
  const r = new Resvg(job.svg, { fitTo: { mode: 'width', value: job.width }, font: { loadSystemFonts: false } });
  fs.writeFileSync(job.png, r.render().asPng());
}
