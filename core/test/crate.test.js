// SPDX-License-Identifier: AGPL-3.0-or-later
// core/crate is a copy of Zeist's engine/chess (core/sync-crate.sh). This test fails when core/crate/src or
// core/crate/Cargo.toml differs from engine/chess at the revision core/crate/SOURCE names, so the two copies can't drift
// unnoticed. It reads a Zeist checkout's git history: ZEIST_REPO, else the zeist folder beside this repository (beside
// the main checkout when run from a git worktree). It is skipped, and says why, only when ZEIST_REPO is unset and no
// checkout is found there. A SOURCE without a revision, a ZEIST_REPO that is not a git checkout, or a checkout without
// the revision (git fetch there) fails.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const CORE = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const ROOT = resolve(CORE, '..');
const SRC = join(CORE, 'crate', 'src');
const git = (cwd, ...args) => execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });

// Only the git history is read, so the checkout may be on any branch.
const usable = (p) => { try { git(p, 'rev-parse', '--git-dir'); return true; } catch { return false; } };

function besideRepo() {
  const places = [resolve(ROOT, '..', 'zeist')];
  try {
    // In a worktree, the main checkout is the parent of the common git folder.
    const common = resolve(ROOT, git(ROOT, 'rev-parse', '--git-common-dir').trim());
    places.push(resolve(dirname(common), '..', 'zeist'));
  } catch {}
  return places.find((p) => existsSync(p) && usable(p));
}

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)]);
}

const revision = readFileSync(join(CORE, 'crate', 'SOURCE'), 'utf8').match(/^Revision: ([0-9a-f]{40})$/m)?.[1];
const given = process.env.ZEIST_REPO ? resolve(process.env.ZEIST_REPO) : null;
const repo = given ?? besideRepo();
const skip = repo ? false : 'ZEIST_REPO is unset and no Zeist checkout is beside this repository (set ZEIST_REPO to compare core/crate with it)';
if (skip) console.log(`# crate check skipped: ${skip}`);

test('core/crate is engine/chess at the revision in core/crate/SOURCE (src and Cargo.toml)', { skip }, () => {
  assert.ok(revision, 'core/crate/SOURCE has no line "Revision: <40-character commit>"');
  assert.ok(usable(repo), `ZEIST_REPO=${repo} is not a git checkout`);
  assert.doesNotThrow(() => git(repo, 'cat-file', '-e', `${revision}^{commit}`),
    `the Zeist checkout at ${repo} lacks revision ${revision} (git fetch there)`);
  const theirs = new Map(git(repo, 'ls-tree', '-r', revision, '--', 'engine/chess/src', 'engine/chess/Cargo.toml').trim().split('\n')
    .filter(Boolean).map((line) => { const [meta, path] = line.split('\t'); return [path.slice('engine/chess/'.length), meta.split(' ')[2]]; }));
  const crate = join(CORE, 'crate');
  const ours = new Map([...files(SRC), join(crate, 'Cargo.toml')].filter((f) => existsSync(f)).map((f) =>
    [relative(crate, f).split('\\').join('/'), execFileSync('git', ['hash-object', '--no-filters', f], { encoding: 'utf8' }).trim()]));
  const differ = [...new Set([...theirs.keys(), ...ours.keys()])].sort()
    .filter((p) => theirs.get(p) !== ours.get(p))
    .map((p) => `${p} (${!ours.has(p) ? 'missing here' : !theirs.has(p) ? 'not in Zeist' : 'changed'})`);
  assert.deepEqual(differ, [], `core/crate differs from Zeist's engine/chess at ${revision.slice(0, 8)}; run core/sync-crate.sh`);
});
