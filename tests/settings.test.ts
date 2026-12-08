import assert from 'node:assert/strict';
import test from 'node:test';
import { readSettings, validPackets } from '../src/settings.ts';

test('fills defaults for packets and save results in older configs', () => {
  const settings = readSettings(JSON.stringify({
    hosts: [], theme: 'dark', interval: 500, timeout: 2_000,
  }));
  assert.equal(settings.packets, 0);
  assert.equal(settings.saveResults, true);
  assert.equal(settings.closeAction, 'tray');
  assert.equal(settings.closeActionConfirmed, false);
  assert.equal(settings.trendBucket, null);
});

test('reads closeActionConfirmed strictly as boolean and defaults to false', () => {
  assert.equal(readSettings('{"hosts":[],"closeAction":"quit","closeActionConfirmed":true}').closeActionConfirmed, true);
  assert.equal(readSettings('{"hosts":[],"closeAction":"tray","closeActionConfirmed":false}').closeActionConfirmed, false);
  assert.equal(readSettings('{"hosts":[],"closeActionConfirmed":"yes"}').closeActionConfirmed, false);
  assert.equal(readSettings(null).closeActionConfirmed, false);
});

test('keeps a valid trend bucket and drops invalid ones', () => {
  assert.equal(readSettings('{"hosts":[],"trendBucket":60000}').trendBucket, 60_000);
  assert.equal(readSettings('{"hosts":[],"trendBucket":1800000}').trendBucket, 1_800_000);
  assert.equal(readSettings('{"hosts":[],"trendBucket":123}').trendBucket, null);
  assert.equal(readSettings('{"hosts":[],"trendBucket":"300000"}').trendBucket, null);
});

test('keeps valid packet counts and falls back for invalid ones', () => {
  assert.equal(readSettings('{"hosts":[],"packets":500}').packets, 500);
  assert.equal(readSettings('{"hosts":[],"packets":100000}').packets, 100_000);
  assert.equal(readSettings('{"hosts":[],"packets":-1}').packets, 0);
  assert.equal(readSettings('{"hosts":[],"packets":100001}').packets, 0);
  assert.equal(readSettings('{"hosts":[],"packets":1.5}').packets, 0);
  assert.equal(readSettings('{"hosts":[],"packets":"20"}').packets, 0);

  assert.equal(readSettings('{"hosts":[],"saveResults":false}').saveResults, false);
  assert.equal(readSettings('{"hosts":[],"saveResults":"no"}').saveResults, true);
  // 旧配置里的时间范围设置已废弃，读取时应被忽略而不是报错。
  assert.equal('range' in readSettings('{"hosts":[],"range":604800000}'), false);

  assert.ok(validPackets(0));
  assert.ok(validPackets(100_000));
  assert.ok(!validPackets(-1));
  assert.ok(!validPackets(100_001));
});
