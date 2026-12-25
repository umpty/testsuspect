const fs = require('node:fs')
const path = require('node:path')

const jest = require.resolve('jest', { paths: [process.cwd()] })
const base = require.resolve('@jest/test-sequencer', { paths: [jest, require.resolve('jest-cli', { paths: [jest] })] })
const { default: Sequencer } = require(base)

const { TESTSUSPECT_TESTS: chosen, TESTSUSPECT_SHUFFLE: seed } = process.env

function hash(text) {
  let hash = Number(seed) >>> 0
  for (let place = 0; place < text.length; place += 1) {
    hash = Math.imul(hash ^ text.charCodeAt(place), 0x9e3779b1)
    hash ^= hash >>> 15
  }
  return hash >>> 0
}

module.exports = class TestsuspectSequencer extends Sequencer {
  sort(tests) {
    if (!chosen) return Array.from(tests).sort((a, b) => hash(a.path) - hash(b.path))
    const files = JSON.parse(fs.readFileSync(chosen, 'utf8')).map((test) => path.resolve(test.file))
    const places = new Map(files.map((file, place) => [file, place]))
    return Array.from(tests)
      .filter((test) => places.has(test.path))
      .sort((a, b) => places.get(a.path) - places.get(b.path))
  }
}
