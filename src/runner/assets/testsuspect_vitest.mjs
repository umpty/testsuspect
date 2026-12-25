import { appendFileSync, readFileSync } from 'node:fs'
import path from 'node:path'

const { TESTSUSPECT_REPORT: report, TESTSUSPECT_TESTS: tests } = process.env

function write(event) {
  if (report) appendFileSync(report, `${JSON.stringify(event)}\n`)
}

function sequencer(Base) {
  const chosen = JSON.parse(readFileSync(tests, 'utf8'))
  const places = new Map(chosen.map((test) => path.resolve(test.file)).map((file, place) => [file, place]))
  const place = (file) => places.get(path.resolve(file.moduleId))
  return class extends Base {
    async sort(files) {
      return files.filter((file) => place(file) !== undefined).sort((a, b) => place(a) - place(b))
    }
  }
}

export default class TestsuspectReporter {
  onInit(vitest) {
    this.vitest = vitest
    const { sequence, fileParallelism, maxWorkers } = vitest.config
    if (tests) sequence.sequencer = sequencer(sequence.sequencer)
    const shuffle = sequence.shuffle?.tests ?? sequence.shuffle
    write({
      event: 'info',
      seed: shuffle ? String(sequence.seed) : null,
      version: vitest.version,
      parallel: fileParallelism && maxWorkers !== 1,
    })
  }

  onTestRunStart() {
    write({ event: 'paths', paths: this.vitest.filenamePattern ?? [] })
  }

  id(test) {
    const file = path.relative(process.cwd(), test.module.moduleId)
    return { file, name: test.fullName, worker: file }
  }

  onTestCaseReady(test) {
    if (test.result().state !== 'skipped') write({ event: 'start', ...this.id(test) })
  }

  onTestCaseResult(test) {
    const { state, errors } = test.result()
    const message = errors?.[0] ? String(errors[0].stack || errors[0].message).slice(0, 2000) : null
    write({ event: 'result', ...this.id(test), result: state, message })
  }

  onTestModuleEnd(module) {
    const [error] = module.errors()
    if (error) {
      const file = path.relative(process.cwd(), module.moduleId)
      write({ event: 'problem', message: `cannot run ${file}\n${String(error.stack || error.message).slice(0, 4000)}` })
    }
  }
}
