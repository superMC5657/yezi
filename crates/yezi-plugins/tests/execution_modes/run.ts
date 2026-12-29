// A controlled runner for the two standalone measurements.
const items = await Bun.file('./items.json').json()
const report = (key: string, data: unknown) => Bun.write('./out/' + key, JSON.stringify(data))

if (process.argv[2] === 'module') {
  const wasm = await import('./module.ts')
  await report('ready', wasm.group(items))
  await report('access', wasm.permissions())
} else if (process.argv[2] === 'container') {
  const sample = (await import('./sample.js')).default
  const run = async (step: string) => {
    await Bun.write('./out/step', step)
    return JSON.parse((await sample.commands.group({ input: { items }, locale: 'en-US' })).content)
  }
  await report('ready', await run('count'))
  await report('access', await run('inspect'))
} else {
  throw Error('unknown trial')
}
// Simulate outstanding work, then let the controller close the job.
await Bun.sleep(15000)
await report('late', true)
