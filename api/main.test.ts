import {test} from 'node:test'
import assert from 'node:assert/strict'
import {schedule} from './main.ts'
import {scan, plugins} from '../plugins/index.ts'

test('finish a failed scan before resuming and stop without scheduling another', async () => {
  const controller = new AbortController()
  const events:string[] = []
  await schedule(controller.signal,async () => {
    events.push('begin')
    await Promise.resolve()
    if (events.length === 1) throw new Error('source down')
    events.push('success')
    controller.abort()
  }, async () => { events.push('delay') }, () => events.push('report'))
  assert.deepEqual(events,['begin','report','delay','begin','success'])
})

test('stop while waiting cancels sleep', async () => {
  const controller = new AbortController()
  let runs = 0
  await schedule(controller.signal, async () => { runs++ }, async () => {
    controller.abort()
    controller.signal.throwIfAborted()
  })
  assert.equal(runs,1)
})

test('a failed plugin cannot prevent another source from appending', async () => {
  const controller = new AbortController()
  const events:string[] = []
  assert.ok(plugins.some(source => source.name === 'lean4human'))
  await assert.rejects(scan('https://example.invalid', id => events.push(id), controller.signal, [
    {name:'unavailable', collect:async () => { throw new Error('source offline') }},
    {name:'other', collect:async (url, append, signal) => {
      assert.equal(url, 'https://example.invalid')
      assert.equal(signal, controller.signal)
      append('other:1', {})
    }},
  ]), AggregateError)
  assert.deepEqual(events,['other:1'])
  await assert.rejects(scan('https://example.invalid', () => {}, controller.signal, [
    {name:'first', collect:async () => { controller.abort() }},
    {name:'stopped', collect:async () => { events.push('unexpected') }},
  ]), {name:'AbortError'})
  assert.deepEqual(events,['other:1'])
})

test('plugin identity cannot collide with a different source', async () => {
  const writes:string[] = []
  await assert.rejects(scan('https://example.invalid', id => writes.push(id), new AbortController().signal, [
    {name:'other', collect:async (_, append) => append('lean4human:1', {})},
    {name:'valid', collect:async (_, append) => append('valid:1', {})},
  ]), AggregateError)
  assert.deepEqual(writes, ['valid:1'])
})
