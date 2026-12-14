// SPDX-License-Identifier: AGPL-3.0-or-later
// core/crate is a copy of Zeist's engine/chess (core/sync-crate.sh). This test fails when core/crate/src differs from
// engine/chess/src at the revision core/crate/SOURCE names, so the two copies can't drift unnoticed. It needs a Zeist
// checkout: ZEIST_REPO, else the zeist folder beside this repository (beside the main checkout when run from a git
// worktree). Without one, or when that checkout lacks the revision (git fetch there), the test is skipped and says why.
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

function zeistRepo() {
  if (process.env.ZEIST_REPO) return [resolve(process.env.ZEIST_REPO)].find((p) => existsSync(join(p, '.git')));
  const places = [];
  places.push(resolve(ROOT, '..', 'zeist'));
  try {
    // In a worktree, the main checkout is the parent of the common git folder.
    const common = resolve(ROOT, git(ROOT, 'rev-parse', '--git-common-dir').trim());
    places.push(resolve(dirname(common), '..', 'zeist'));
  } catch {}
  // Only the git history is read, so the checkout may be on any branch.
  return places.find((p) => existsSync(join(p, '.git')));
}

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)]);
}

const revision = readFileSync(join(CORE, 'crate', 'SOURCE'), 'utf8').match(/^Revision: ([0-9a-f]{40})$/m)?.[1];
const repo = zeistRepo();
let skip = false;
if (!repo) skip = 'no Zeist checkout beside this repository (set ZEIST_REPO to compare core/crate/src with it)';
else {
  try { git(repo, 'cat-file', '-e', `${revision}^{commit}`); } catch {
    skip = `the Zeist checkout at ${repo} lacks revision ${revision} (git fetch there)`;
  }
}
if (skip) console.log(`# crate check skipped: ${skip}`);

test('core/crate/src is engine/chess/src at the revision in core/crate/SOURCE', { skip }, () => {
  assert.ok(revision, 'core/crate/SOURCE names a revision');
  const theirs = new Map(git(repo, 'ls-tree', '-r', revision, '--', 'engine/chess/src').trim().split('\n').filter(Boolean)
    .map((line) => { const [meta, path] = line.split('\t'); return [path.slice('engine/chess/src/'.length), meta.split(' ')[2]]; }));
  const ours = new Map(files(SRC).map((f) => [relative(SRC, f).split('\\').join('/'),
    execFileSync('git', ['hash-object', '--no-filters', f], { encoding: 'utf8' }).trim()]));
  const differ = [...new Set([...theirs.keys(), ...ours.keys()])].sort()
    .filter((p) => theirs.get(p) !== ours.get(p))
    .map((p) => `${p} (${!ours.has(p) ? 'missing here' : !theirs.has(p) ? 'not in Zeist' : 'changed'})`);
  assert.deepEqual(differ, [], `core/crate/src differs from Zeist's engine/chess/src at ${revision.slice(0, 8)}; run core/sync-crate.sh`);
});
