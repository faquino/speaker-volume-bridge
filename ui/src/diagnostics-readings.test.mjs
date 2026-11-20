import test from 'node:test';
import assert from 'node:assert/strict';
import { DiagnosticsReadings, inputFormatText } from './diagnostics-readings.ts';

test('a reading that started earlier and ends later is not shown', () => {
  const readings = new DiagnosticsReadings(3_000);
  const refresh = readings.begin();
  const poll = readings.beginPoll(0, true);
  assert.equal(readings.accept(poll), true);
  assert.equal(readings.accept(refresh), false);
  assert.equal(readings.accept(poll), false);
});

test('one periodic reading at a time, a full interval after the last one ends', () => {
  const readings = new DiagnosticsReadings(3_000);
  const first = readings.beginPoll(0, true);
  assert.notEqual(first, undefined);
  // Still running: a slow speaker does not pile readings up.
  assert.equal(readings.beginPoll(10_000, true), undefined);
  readings.endPoll(10_000);
  assert.equal(readings.beginPoll(12_999, true), undefined);
  assert.notEqual(readings.beginPoll(13_000, true), undefined);
});

test('no periodic reading while the page is not shown', () => {
  const readings = new DiagnosticsReadings(3_000);
  assert.equal(readings.beginPoll(0, false), undefined);
  assert.notEqual(readings.beginPoll(0, true), undefined);
});

test('readings asked for by a refresh or an action run alongside the periodic one', () => {
  const readings = new DiagnosticsReadings(3_000);
  const poll = readings.beginPoll(0, true);
  const action = readings.begin();
  assert.ok(action > poll);
  assert.equal(readings.accept(action), true);
});

test('an input format the speaker does not report shows as unavailable', () => {
  assert.equal(inputFormatText(null), 'Unavailable');
  assert.equal(inputFormatText(undefined), 'Unavailable');
  assert.equal(inputFormatText('PCM 2.0 no audio'), 'PCM 2.0 no audio');
});
