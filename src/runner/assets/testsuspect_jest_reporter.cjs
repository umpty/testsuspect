const fs = require('node:fs')
const path = require('node:path')

const report = process.env.TESTSUSPECT_REPORT

function write(event) {
  if (report) fs.appendFileSync(report, `${JSON.stringify(event)}\n`)
}

module.exports = class TestsuspectReporter {
  constructor(config) {
    this.root = process.cwd()
    this.seen = new Map()
    write({
      event: 'info',
      seed: config.randomize ? String(config.seed) : null,
      paths: config.nonFlagArgs ?? [],
      parallel: config.maxWorkers > 1 && !config.runInBand,
    })
  }

  id(test, name) {
    return { file: path.relative(this.root, test.path), name }
  }

  onTestCaseStart(test, start) {
    write({ event: 'start', ...this.id(test, start.fullName), worker: test.path })
  }

  onTestCaseResult(test, result) {
    const seen = this.seen.get(test.path) ?? new Map()
    this.seen.set(test.path, seen.set(result.fullName, (seen.get(result.fullName) ?? 0) + 1))
    this.result(test, result)
  }

  onTestFileResult(test, results) {
    const seen = this.seen.get(test.path) ?? new Map()
    for (const result of results.testResults) {
      const count = seen.get(result.fullName) ?? 0
      if (count > 0) seen.set(result.fullName, count - 1)
      else this.result(test, result)
    }
    if (results.testExecError) {
      const message = String(results.failureMessage ?? results.testExecError.message)
      write({ event: 'problem', message: `cannot run ${this.id(test, '').file}\n${message.slice(0, 4000)}` })
    }
    this.seen.delete(test.path)
  }

  result(test, { fullName, status, failureMessages }) {
    const message = status === 'failed' ? String(failureMessages?.[0] ?? '').slice(0, 2000) : null
    write({ event: 'result', ...this.id(test, fullName), worker: test.path, result: ['passed', 'failed'].includes(status) ? status : 'skipped', message })
  }

  getLastError() {}
}
