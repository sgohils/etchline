// Cross-check Gerber and drill geometry using the tracespace parser.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { createRequire } = require('node:module');
const { join, resolve } = require('node:path');

const [output, modules] = process.argv.slice(2);
if (!output || !modules) {
  throw new Error('usage: verify-fab-parser.cjs OUTPUT_DIR PARSER_INSTALL_DIR');
}
const load = createRequire(resolve(modules, 'package.json'));
const makeParser = load('gerber-parser');
const { version } = load('gerber-parser/package.json');
const expected = JSON.parse(readFileSync(join(output, 'expected-geometry.json')));

function point([x, y]) {
  return [x, y].map((mm) => {
    const um = Math.round(mm * 1000);
    assert.ok(Math.abs(mm * 1000 - um) < 1e-6);
    return um;
  });
}

function stroke(a, b, diameter) {
  const [first, second] = a[0] < b[0] || (a[0] === b[0] && a[1] <= b[1])
    ? [a, b] : [b, a];
  return [first, second, point([diameter, 0])[0]];
}

for (const [name, geometry] of Object.entries(expected)) {
  const parser = makeParser();
  const warnings = new Set();
  parser.on('warning', ({ message }) => warnings.add(message));
  const program = parser.parseSync(readFileSync(join(output, name), 'utf8'));
  assert.equal(program.at(-1).type, 'done', name);
  assert.ok(program.some((cmd) => cmd.type === 'set' && cmd.prop === 'units' && cmd.value === 'mm'), name);
  if (name.endsWith('.gbr')) {
    assert.deepEqual(parser.format.places, [4, 6], name);
  }

  const tools = new Map();
  const actual = [];
  let diameter;
  let start;
  for (const command of program) {
    if (command.type === 'tool') {
      assert.equal(command.tool.shape, 'circle');
      tools.set(command.code, command.tool.params[0]);
    } else if (command.type === 'set' && command.prop === 'tool') {
      diameter = tools.get(command.value);
      assert.ok(diameter > 0, name);
    } else if (command.type === 'op') {
      const at = point([command.coord.x, command.coord.y]);
      if (command.op === 'flash') {
        actual.push(stroke(at, at, diameter));
      } else if (command.op === 'int') {
        actual.push(stroke(start, at, diameter));
      } else {
        assert.equal(command.op, 'move');
      }
      start = at;
    }
  }

  const normalized = (values) => values.map((shape) => JSON.stringify(shape)).sort();
  assert.deepEqual(normalized(actual), normalized(geometry), name);
  console.log(`tracespace gerber-parser ${version}: ${name}, ${actual.length} primitives`);
  for (const message of warnings) {
    console.log(`  reader warning: ${message}`);
  }
}
