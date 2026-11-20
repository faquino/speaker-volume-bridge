import assert from 'node:assert/strict';
import test from 'node:test';
import { canApplyRefresh, canApplySpeakerReading, newerConfiguration } from './refresh-state.ts';

test('background refresh never overwrites edits, pending writes, or newer reads', () => {
  assert.equal(canApplyRefresh(1, 1, 0, 0, false), true);
  assert.equal(canApplyRefresh(1, 2, 0, 0, false), false);
  assert.equal(canApplyRefresh(1, 1, 0, 1, false), false);
  assert.equal(canApplyRefresh(1, 1, 0, 0, true), false);
});

test('a refresh never draws a configuration older than the one shown', () => {
  const read = { configurationRevision: 4, name: 'read' };
  const shown = { configurationRevision: 5, name: 'shown' };
  assert.equal(newerConfiguration(read, shown), shown);
  assert.equal(newerConfiguration(shown, read), shown);
  assert.equal(newerConfiguration({ ...read, configurationRevision: 5 }, shown).name, 'read');
  // The desktop app has no revisions: the refresh's own reading stands.
  assert.equal(newerConfiguration({ name: 'read' }, { name: 'shown' }).name, 'read');
});

test('an older speaker reading still applies until a newer one has', () => {
  // A reading overlapped by a newer one that has not finished yet.
  assert.equal(canApplySpeakerReading(1, 0, 0, 0, false), true);
  // The newer one finished first: the older one must not undo it.
  assert.equal(canApplySpeakerReading(1, 2, 0, 0, false), false);
  assert.equal(canApplySpeakerReading(2, 1, 0, 0, false), true);
  // Edits and writes still win.
  assert.equal(canApplySpeakerReading(2, 1, 0, 1, false), false);
  assert.equal(canApplySpeakerReading(2, 1, 0, 0, true), false);
});
