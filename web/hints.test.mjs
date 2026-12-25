// The hints (hints.js): each button in the page's sources has one, and what a card says of a button's state.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { HINTS, hintOf } from './hints.js';

const here = new URL('.', import.meta.url);
const files = readdirSync(here).filter((f) => f === 'index.html' || (f.endsWith('.js') && f !== 'hints.js'));
// what the last part of each selector asks for: an id, a class, a data attribute (with its value, where given)
const asked = HINTS.flatMap(([selector]) => selector.split(',').map((s) => s.trim().split(' ').pop()));

test('each button of the page has a hint', () => {
  let count = 0;
  const without = [];
  for (const f of files) {
    for (const [tag] of readFileSync(new URL(f, here), 'utf8').matchAll(/<button\b[^>]*>/g)) {
      count++;
      const id = tag.match(/ id="([^"]+)"/)?.[1], classes = tag.match(/ class="([^"]+)"/)?.[1].split(' ') ?? [];
      const data = [...tag.matchAll(/ (data-[a-z]+)(?:="([^"]*)")?/g)];
      const has = asked.some((s) => s === `#${id}` || classes.some((c) => s === `.${c}`)
        || data.some(([, name, value]) => s === `[${name}]` || s === `[${name}="${value}"]` || (value?.includes('${') && s.startsWith(`[${name}=`))));
      if (!has) without.push(`${f}: ${tag}`);
    }
  }
  assert.ok(count > 70, `only ${count} buttons found: does the search still read the sources?`);
  assert.deepEqual(without, []);
});

test('each hint says when to use its button, and in few words', () => {
  for (const [selector, hint] of HINTS) {
    if (selector !== '[data-m]') assert.ok(hint.when, selector);
    for (const text of [hint.what, hint.when, hint.off]) if (typeof text === 'string') assert.ok(text.length <= 220 && text.endsWith('.'), `${selector}: ${text}`);
  }
});

const button = (selector, more = {}) => ({ matches: (s) => s.split(', ').includes(selector), textContent: ' Save ', disabled: false, ...more });

test('a disabled button says why, from its title where the title tells', () => {
  assert.equal(hintOf(button('#keep'), 'Save the model').off, '');
  assert.equal(hintOf(button('#keep', { disabled: true }), 'Save: once a file is open').off, 'It will be, once a file is open');
  assert.equal(hintOf(button('#step', { disabled: true }), 'STEP: no solid for this painting: open edges').off, 'No solid for this painting: open edges');
  assert.equal(hintOf(button('#paint', { disabled: true }), 'Paint the mesh').off, 'Open a file first.');
  assert.equal(hintOf(button('label:has(> #clouds)', { disabled: undefined, control: { disabled: true } }), '').off.startsWith('There are no regions'), true);
});

test('the card is headed by the button\'s text, and told by its title where the title is its state', () => {
  assert.equal(hintOf(button('#keep'), '').name, 'Save');
  assert.equal(hintOf(button('#edges'), 'The mesh\'s edges: off').what, 'The mesh\'s edges: off');
  assert.equal(hintOf(button('.nc-cell'), 'Front and right').what, 'Turns the view to: front and right.');
  assert.equal(hintOf(button('#none'), 'x'), null);
});

test('Extrusion has a hint of its own among the kinds, by its number in edit.js', () => {
  const kinds = readFileSync(new URL('edit.js', here), 'utf8').match(/const KINDS = \[([^\]]+)\]/)[1].split(',').map((k) => k.trim().slice(1, -1));
  const n = kinds.indexOf('extrusion');
  for (const name of ['data-retype', 'data-retypeall']) {
    const kind = (k) => hintOf({ matches: (s) => s === `[${name}]` || s === `[${name}="${k}"]`, textContent: '', disabled: false }, '').what;
    assert.match(kind(n), /swept straight/);
    assert.match(kind(1), /this kind of surface/);
  }
});
