import assert from 'node:assert/strict';
import test from 'node:test';
import { MonitorClient, type MonitorTarget } from '../src/monitor.ts';

const targets: MonitorTarget[] = [{ id: 'a', host: '127.0.0.1' }];

function deferred<T>() {
  return Promise.withResolvers<T>();
}

/** 让已排队的微任务/链式回调跑完。 */
function tick(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

test('serializes start, pause and restart in command order', async () => {
  const calls: string[] = [];
  const gates = [deferred<void>(), deferred<void>(), deferred<void>()];
  const monitor = new MonitorClient((command) => {
    const gate = gates[calls.length];
    calls.push(command);
    return gate.promise;
  }, true, () => true);

  const started = monitor.start(1_000, 1_000, targets);
  const paused = monitor.pause();
  const restarted = monitor.start(1_000, 1_000, targets);

  assert.deepEqual(calls, []);
  await tick();
  assert.deepEqual(calls, ['monitor_start']);

  gates[0].resolve();
  await started;
  await tick();
  assert.deepEqual(calls, ['monitor_start', 'monitor_pause']);

  gates[1].resolve();
  await paused;
  await tick();
  assert.deepEqual(calls, ['monitor_start', 'monitor_pause', 'monitor_start']);

  gates[2].resolve();
  await restarted;
});

test('merges concurrent pause requests into a single command', async () => {
  const calls: string[] = [];
  const gate = deferred<void>();
  const monitor = new MonitorClient(() => {
    calls.push('monitor_pause');
    return gate.promise;
  }, true, () => false);

  const first = monitor.pause();
  const second = monitor.pause();
  assert.equal(first, second);
  await tick();
  assert.deepEqual(calls, ['monitor_pause']);

  gate.resolve();
  await Promise.all([first, second]);
});

test('only syncs targets while monitoring is active', async () => {
  const calls: string[] = [];
  let running = false;
  const monitor = new MonitorClient((command) => {
    calls.push(command);
    return Promise.resolve();
  }, true, () => running);

  await monitor.update(1_000, 1_000, targets);
  assert.deepEqual(calls, []);
  running = true;
  await monitor.update(1_000, 1_000, targets);
  assert.deepEqual(calls, ['monitor_update']);
});

test('does nothing without the desktop backend', async () => {
  const calls: string[] = [];
  const monitor = new MonitorClient((command) => {
    calls.push(command);
    return Promise.resolve();
  }, false, () => true);

  await monitor.start(1_000, 1_000, targets);
  await monitor.pause();
  await monitor.update(1_000, 1_000, targets);
  assert.deepEqual(calls, []);
});

test('keeps the queue usable after a failed start', async () => {
  const calls: string[] = [];
  let failure: Error | null = new Error('boom');
  const monitor = new MonitorClient((command) => {
    calls.push(command);
    return failure ? Promise.reject(failure) : Promise.resolve();
  }, true, () => true);

  await assert.rejects(monitor.start(1_000, 1_000, targets), /boom/);
  failure = null;
  await monitor.start(1_000, 1_000, targets);
  assert.deepEqual(calls, ['monitor_start', 'monitor_start']);
});
