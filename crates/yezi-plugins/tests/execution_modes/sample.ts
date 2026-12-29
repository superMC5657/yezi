// Both Bun trials use identical JS bytes. A sidecar in the test runtime directory
// names only files and a loopback server created by this test.
type Item = { name: string; license: string | null }
type Context = { input: { items: Item[] }; locale: string }
const fixture: Record<string, string> = await Bun.file(process.execPath + '.lab.json').json()

async function allowed(work: () => Promise<boolean>) {
  try { return await work() } catch { return false }
}

async function checkAccess() {
  const read = (path: string) => allowed(async () => await Bun.file(path).text() === 'fixture')
  return {
    own: await read(fixture.own),
    local: await read(fixture.local),
    peer: await read(fixture.peer),
    write: await allowed(async () => await Bun.write(fixture.testWrite, 'fixture') === 7),
    loopback: await allowed(async () => {
      const response = await fetch(fixture.endpoint, { redirect: 'error', signal: AbortSignal.timeout(1500) })
      return await response.text() === 'fixture'
    }),
    child: await allowed(async () => {
      const child = Bun.spawnSync([process.execPath, '--version'], { stdout: 'ignore', stderr: 'ignore' })
      return child.success
    }),
  }
}

export default {
  commands: {
    async group(ctx: Context) {
      if (ctx.locale !== 'en-US') throw Error('unexpected locale')
      const step = await Bun.file(fixture.step).text()
      if (step === 'pending') {
        await Bun.write(fixture.started, 'pending')
        await Bun.sleep(15000)
        await Bun.write(fixture.late, 'unexpected')
      }
      const counts = [0, 0, 0]
      for (const row of ctx.input.items) counts[row.license === 'MIT' ? 0 : row.license === 'MPL-2.0' ? 1 : 2]++
      const value = step === 'inspect' ? await checkAccess() : counts
      return { type: 'text', content: JSON.stringify(value) }
    },
  },
}
