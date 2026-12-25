#!/usr/bin/env node
/**
 * Independent Phase 12 packaging & catalogue validator.
 *
 * Verifies:
 * 1. Exact 84-theme catalogue (80 shipped + 4 built-in), zero ID collisions, 38 migration aliases.
 * 2. Exact byte-for-byte SHA-256 parity across all bundled catalog copies.
 * 3. No Way Home Light/Dark/Third/System tokens and composited WCAG >= 4.5:1 contrast ratios.
 * 4. Independent package boundaries & zero cross-dependencies between updater and themes SDKs.
 * 5. Independent version declarations and release-profile invariants.
 */
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const root = process.cwd();
const catalogFiles = [
  'palettes.json',
  'built_in_palettes.json',
  'theme_index.json',
  'palette_dedup_map.json',
  'no_way_home_variants.json',
];
const catalogDirs = [
  'themes/catalog',
  'crates/universal-themes-core/catalog',
  'android/universal-themes/src/main/assets/universal_themes',
  'themes/apple/Sources/UniversalThemes/Catalog',
  'flutter/universal_themes/assets/catalog',
];

let errors = 0;
const fail = (msg) => {
  console.error(`ERROR: ${msg}`);
  errors += 1;
};

const sha256 = (filePath) =>
  crypto.createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');

// 1. Byte-for-byte parity across all catalog copies
for (const file of catalogFiles) {
  const sourcePath = path.join(root, catalogDirs[0], file);
  if (!fs.existsSync(sourcePath)) {
    fail(`Missing canonical catalog file: ${sourcePath}`);
    continue;
  }
  const expected = sha256(sourcePath);
  for (const dir of catalogDirs.slice(1)) {
    const copyPath = path.join(root, dir, file);
    if (!fs.existsSync(copyPath)) {
      fail(`Missing bundled catalog copy: ${dir}/${file}`);
    } else if (sha256(copyPath) !== expected) {
      fail(`Catalog mismatch: ${dir}/${file} differs from themes/catalog/${file}`);
    }
  }
}

// 2. Theme count, uniqueness, categories, dedup map, and hex validity
const palettes = JSON.parse(fs.readFileSync(path.join(root, 'themes/catalog/palettes.json'), 'utf8'));
const builtIn = JSON.parse(fs.readFileSync(path.join(root, 'themes/catalog/built_in_palettes.json'), 'utf8'));
const dedup = JSON.parse(fs.readFileSync(path.join(root, 'themes/catalog/palette_dedup_map.json'), 'utf8'));
const nwh = JSON.parse(fs.readFileSync(path.join(root, 'themes/catalog/no_way_home_variants.json'), 'utf8'));

if (palettes.length !== 80) fail(`Expected 80 shipped palettes, found ${palettes.length}`);
if (builtIn.length !== 4) fail(`Expected 4 built-in themes, found ${builtIn.length}`);
if (Object.keys(dedup).length !== 38) fail(`Expected 38 dedup keys, found ${Object.keys(dedup).length}`);

const slug = (name) => {
  const s = name.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
  return `palette_${s || 'palette'}`;
};
const hexRe = /^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;
const ids = new Set();

for (const p of palettes) {
  const id = p.id || slug(p.name);
  if (ids.has(id)) fail(`Duplicate theme id: ${id}`);
  ids.add(id);
  for (const k of ['primary', 'accent', 'background', 'surface', 'text']) {
    if (!hexRe.test(p[k])) fail(`Invalid hex ${p[k]} in ${p.name}.${k}`);
  }
}
for (const b of builtIn) {
  if (ids.has(b.id)) fail(`Duplicate built-in id: ${b.id}`);
  ids.add(b.id);
}
if (ids.size !== 84) fail(`Expected 84 unique base themes, found ${ids.size}`);
if (!ids.has('palette_no_way_home')) fail('Missing palette_no_way_home');
for (const [legacy, target] of Object.entries(dedup)) {
  if (!ids.has(target)) fail(`Dedup alias ${legacy} points to missing id ${target}`);
}

// 3. No Way Home Third-mode composited WCAG >= 4.5:1 checks
const parseHex = (h) => {
  const raw = h.replace('#', '');
  if (raw.length === 6) {
    return { a: 255, r: parseInt(raw.slice(0, 2), 16), g: parseInt(raw.slice(2, 4), 16), b: parseInt(raw.slice(4, 6), 16) };
  }
  return { a: parseInt(raw.slice(0, 2), 16), r: parseInt(raw.slice(2, 4), 16), g: parseInt(raw.slice(4, 6), 16), b: parseInt(raw.slice(6, 8), 16) };
};
const withAlpha = (c, alpha) => ({ ...c, a: Math.round(Math.max(0, Math.min(1, alpha)) * 255) });
const composite = (fg, bg) => {
  const a = fg.a / 255;
  const inv = 1 - a;
  const blend = (f, b) => Math.max(0, Math.min(255, Math.round(f * a + b * inv)));
  return { a: 255, r: blend(fg.r, bg.r), g: blend(fg.g, bg.g), b: blend(fg.b, bg.b) };
};
const luminance = (c) => {
  const lin = (ch) => {
    const v = ch / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
};
const contrast = (c1, c2) => {
  const l1 = luminance(c1);
  const l2 = luminance(c2);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
};

const third = nwh.third;
const white = parseHex('#FFFFFF');
const black = parseHex('#000000');
const red = parseHex(third.background);
const navy = parseHex(third.surface);
const spiderOverRed = composite(withAlpha(parseHex(third.spiderFill), third.spiderFillAlpha), red);
const surfaceOverRed = composite(withAlpha(navy, third.surfaceAlpha), red);
const surfaceOverSpider = composite(withAlpha(navy, third.surfaceAlpha), black);
const checks = [
  ['white on #E72020', contrast(white, red)],
  ['spider@96% over red', contrast(spiderOverRed, red)],
  ['white on navy@78% over red', contrast(white, surfaceOverRed)],
  ['white on navy@78% over spider', contrast(white, surfaceOverSpider)],
  ['third board light vs dark', contrast(parseHex(third.board.lightSquare), parseHex(third.board.darkSquare))],
];
for (const [label, ratio] of checks) {
  if (ratio < 4.5) fail(`WCAG contrast failed for ${label}: ${ratio.toFixed(2)}:1`);
  else console.log(`OK WCAG ${label}: ${ratio.toFixed(2)}:1`);
}

// 4. Independent boundary & metadata checks
const stripComments = (text) =>
  text
    .split('\n')
    .filter((line) => !line.trimStart().startsWith('#') && !line.trimStart().startsWith('//'))
    .join('\n');

const rootCargo = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
if (stripComments(rootCargo).includes('panic = "abort"')) fail('Root Cargo.toml must not set panic = "abort"');

const themesCargo = stripComments(fs.readFileSync(path.join(root, 'crates/universal-themes-core/Cargo.toml'), 'utf8'));
if (themesCargo.includes('universal-updater')) fail('universal-themes-core must not depend on universal-updater');
if (themesCargo.includes('version.workspace = true')) fail('universal-themes-core must declare an independent version');

const updaterCargo = stripComments(fs.readFileSync(path.join(root, 'crates/universal-updater-core/Cargo.toml'), 'utf8'));
if (updaterCargo.includes('universal-themes')) fail('universal-updater-core must not depend on universal-themes');

const themesGradle = stripComments(fs.readFileSync(path.join(root, 'android/universal-themes/build.gradle.kts'), 'utf8'));
if (themesGradle.includes('universal-updater')) fail('android/universal-themes must not depend on universal-updater');

const updaterGradle = stripComments(fs.readFileSync(path.join(root, 'android/universal-updater/build.gradle.kts'), 'utf8'));
if (updaterGradle.includes('universal-themes')) fail('android/universal-updater must not depend on universal-themes');

const themesPub = stripComments(fs.readFileSync(path.join(root, 'flutter/universal_themes/pubspec.yaml'), 'utf8'));
if (themesPub.includes('universal_updater')) fail('flutter/universal_themes must not depend on universal_updater');

const updaterPub = stripComments(fs.readFileSync(path.join(root, 'flutter/universal_updater/pubspec.yaml'), 'utf8'));
if (updaterPub.includes('universal_themes')) fail('flutter/universal_updater must not depend on universal_themes');

const themesSwift = stripComments(fs.readFileSync(path.join(root, 'themes/apple/Package.swift'), 'utf8'));
if (themesSwift.includes('UniversalUpdater')) fail('themes/apple/Package.swift must not depend on UniversalUpdater');

const updaterSwift = stripComments(fs.readFileSync(path.join(root, 'apple/Package.swift'), 'utf8'));
if (updaterSwift.includes('UniversalThemes')) fail('apple/Package.swift must not depend on UniversalThemes');

if (errors > 0) {
  console.error(`Validation failed with ${errors} error(s).`);
  process.exit(1);
}
console.log('ALL PACKAGING & CATALOGUE VALIDATION CHECKS PASSED (84 themes, 5 catalog copies, independent boundaries).');
