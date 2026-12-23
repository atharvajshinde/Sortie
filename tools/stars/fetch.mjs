// Makes data/sky/stars.csv, the stars down to magnitude 6.5, from Wikidata
// (CC0). Usage: node tools/stars/fetch.mjs data/sky/stars.csv
//
// Stars are asked for by their number in the Bright Star Catalogue, in small
// groups to go easy on the public server. Each line: right ascension and
// declination of 2000 in degrees, V magnitude, B - V colour; brightest first.
import fs from 'node:fs';

const LAST = 9110;
const GROUP = 350;
const FAINTEST = 6.5;
// Novae and clusters that have a number but are no stars.
const NO_STARS = new Set([
  92, 95, 182, 1057, 1841, 2472, 2496, 3515, 3671, 6309, 6515, 7189, 7539, 8296,
]);
// Of a star without a known colour: like the Sun.
const USUAL_COLOUR = 0.6;

async function ask(query) {
  for (let tries = 0; tries < 5; tries++) {
    const reply = await fetch('https://query.wikidata.org/sparql', {
      method: 'POST',
      headers: {
        Accept: 'text/csv',
        'User-Agent': 'star-table-script/1.0',
        'Content-Type': 'application/x-www-form-urlencoded',
      },
      body: `query=${encodeURIComponent(query)}`,
    });
    const text = (await reply.text()).trim();
    if (reply.ok && !text.includes('Exception')) {
      return text.split(/\r?\n/).slice(1).map((line) => line.split(','));
    }
    await new Promise((done) => setTimeout(done, 6000));
  }
  throw new Error('the server does not answer');
}

const stars = new Map();
for (let first = 1; first <= LAST; first += GROUP) {
  const codes = Array.from({ length: GROUP }, (_, i) => `"HR ${first + i}"`).join(' ');
  const rows = await ask(`
    SELECT ?code ?s (SAMPLE(?r) AS ?ra) (SAMPLE(?d) AS ?dec) (MIN(?v0) AS ?v) (MIN(?b0) AS ?b)
    WHERE {
      VALUES ?code { ${codes} }
      ?s wdt:P528 ?code; wdt:P6257 ?r; wdt:P6258 ?d.
      ?s p:P1215 ?vs. ?vs pq:P1227 wd:Q4892529; ps:P1215 ?v0.
      OPTIONAL { ?s p:P1215 ?bs. ?bs pq:P1227 wd:Q6746395; ps:P1215 ?b0 }
    } GROUP BY ?code ?s`);
  for (const [code, , ra, dec, v, b] of rows) {
    const star = { ra: +ra, dec: +dec, v: +v, bv: b === '' ? USUAL_COLOUR : +b - +v };
    const known = stars.get(code);
    const usable = Number.isFinite(star.ra + star.dec + star.v) && star.v <= FAINTEST;
    if (usable && !NO_STARS.has(+code.slice(3)) && (!known || star.v < known.v)) {
      stars.set(code, star);
    }
  }
  console.log(`${first + GROUP - 1} of ${LAST}`);
}
const lines = [...stars.values()]
  .sort((a, b) => a.v - b.v || a.ra - b.ra)
  .map((s) =>
    [s.ra.toFixed(3), s.dec.toFixed(3), s.v.toFixed(2), Math.min(2, Math.max(-0.4, s.bv)).toFixed(2)].join(),
  );
fs.writeFileSync(process.argv[2], `${lines.join('\n')}\n`);
console.log(`${lines.length} stars`);
