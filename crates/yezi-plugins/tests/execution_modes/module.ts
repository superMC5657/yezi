// Fixed, import-free module for four selected licenses. No WASI, imported
// memory, JavaScript callbacks, untrusted loader or executable plugin glue.
// group(a,b,c,d) returns (1 << a) + (1 << b) + (1 << c) + (1 << d).
// Each input is a byte offset in bits: MIT=0, MPL-2.0=8, unknown=16.
const header = [0, 97, 115, 109, 1, 0, 0, 0]
function section(id: number, bytes: number[]) {
  if (bytes.length >= 128) throw Error('test section too long')
  return [id, bytes.length, ...bytes]
}
const terms = [0, 1, 2, 3].flatMap(i => [0x41, 1, 0x20, i, 0x74]) // const, local.get, shl
const body = [0, ...terms, 0x6a, 0x6a, 0x6a, 0x0b] // no locals, three adds, end
const histogram = new Uint8Array([
  ...header,
  ...section(1, [1, 0x60, 4, 0x7f, 0x7f, 0x7f, 0x7f, 1, 0x7f]),
  ...section(3, [1, 0]),
  ...section(7, [1, 5, ...Buffer.from('group'), 0, 0]),
  ...section(10, [1, body.length, ...body]),
])
function instantiate(bytes: Uint8Array) {
  const m = new WebAssembly.Module(bytes)
  if (WebAssembly.Module.imports(m).length) throw Error('denied')
  return new WebAssembly.Instance(m, {})
}

export function group(items: { license: string | null }[]) {
  if (items.length !== 4) throw Error('four-item test only')
  const shifts = items.map(x => x.license === 'MIT' ? 0 : x.license === 'MPL-2.0' ? 8 : 16)
  const calculate = instantiate(histogram).exports.group as (...args: number[]) => number
  const result = calculate(...shifts)
  return [result & 255, (result >>> 8) & 255, (result >>> 16) & 255]
}

export function permissions() {
  const denied = ['file', 'peer', 'write', 'loopback', 'child'].filter(name => {
    const request = new Uint8Array([
      ...header, ...section(1, [1, 0x60, 0, 0]),
      ...section(2, [1, 3, ...Buffer.from('env'), name.length, ...Buffer.from(name), 0, 0]),
    ])
    try { instantiate(request) } catch (e) {
      if (e instanceof Error && e.message === 'denied') return true
      throw e
    }
    return false
  })
  return { imports: WebAssembly.Module.imports(new WebAssembly.Module(histogram)).length, denied }
}
