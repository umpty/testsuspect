<img src=".github/logo.svg" width="72" height="72" alt="">

# testsuspect

Finds which test makes another test fail, and tells a real order dependency from plain randomness.

Not released yet.

## Install and update

```sh
curl -fsSL https://raw.githubusercontent.com/umpty/install/main/install.sh | sh -s -- testsuspect
```

Run the same command again to update. With Homebrew: `brew install umpty/tap/testsuspect` and `brew upgrade`.

## Usage

Put it in front of the command that runs your tests:

```sh
testsuspect find pytest
```

```
test_total.py::test_total fails after test_cart.py::test_discount

  with       failed in 3 of 3 runs
  without    failed in 0 of 5 runs
  error      assert 80 == 100
  show it    pytest test_cart.py::test_discount test_total.py::test_total
```

It runs the suite once as you do, and explains each test that fails: alone, then after fewer and fewer of the tests that ran before it. More examples:

```sh
testsuspect find --test test_total npx vitest run
testsuspect find --shuffle 20 go test ./cart
testsuspect find --reset 'dropdb --if-exists test; createdb test' bundle exec rspec
testsuspect find --json --max-runs 100 vendor/bin/phpunit
```

`--test` explains one test, also one that passes in the suite and fails alone. `--shuffle` tries random orders when nothing fails. `--reset` puts back what tests leave outside of the process. `testsuspect help find` describes every option and the JSON output, `testsuspect completions <shell>` prints a completion script and `testsuspect man` the manual page.

### What it can tell

| Answer | Means |
|---|---|
| fails after another test | That test changes something. Without it the failure is gone |
| fails after these 2 tests together | Neither is enough alone, or the runner cannot run one without the other, which it says |
| fails after any test of a file | Loading the file does it, or its set-up, or each of its tests |
| passes only after another test | The test needs what the other leaves behind |
| fails alone too | No other test is needed now. Without `--reset` that can also be something the first run left behind |
| fails by itself, not because of another test | The same with `--reset`, so nothing was left behind |
| fails at random | It fails in some runs, also alone. The numbers are there, and nobody is blamed |
| something that stays behind between runs | A file or a database, not the order. See `--reset` |
| not again, or not certain | What was seen, and in how many runs |

A hang and a crash of the runner are explained like a failure. When the runner fails and none of its tests does, as with a coverage threshold or a leaked timer, that is an error with exit code 3.

### When the failure is not certain

A plain bisection trusts every run. When a failure shows in some runs only, it ends without an answer or at a wrong test. Here every step weighs all runs so far, and a test is named when fresh runs with it and without it differ by more than chance explains. On 5000 invented suites of 1000 tests of each kind, next to a plain bisection, written after the steps of detect-test-pollution:

| Suite | Right | Wrong test named | No answer | Runs | Plain: right | Plain: wrong test | Plain: runs |
|---|---|---|---|---|---|---|---|
| One polluter, always | 100 % | 0 % | 0 % | 19 | 100 % | 0 % | 13 |
| One, shows in 60 % of the runs | 97.2 % | 0.1 % | 2.7 % | 76 | 4.2 % | 0 % | 9 |
| Two that only work together | 100 % | 0 % | 0 % | 43 | 0 % | 0 % | 13 |
| Two together, 60 % | 83.6 % | 0.04 % | 16.3 % | 147 | 0 % | 0 % | 9 |
| Any test of one file | 100 % | 0 % | 0 % | 21 | 0 % | 100 % * | 13 |
| A cleaner in between | 100 % | 0 % | 0 % | 19 | 100 % | 0 % | 13 |
| Random, fails in 20 % | 90.3 % | 0.6 % | 9.1 % | 63 | 0 % | 3.7 % | 4 |
| Random, fails in 50 % | 85.2 % | 0.5 % | 14.1 % | 21 | 0 % | 12.8 % | 4 |

\* It names one test of that file, which does show the failure, but not that the file is the cause.

Right is the cause, or that the test fails at random. "No answer" also counts a random test that failed alone three times in a row and is reported as failing alone too. One certain polluter takes 6 runs more than a bisection and 1150 instead of 2012 executed tests, because the whole suite is not run a second time. `cargo bench --bench search` measures this.

### Runners

| Runner | Order that can be forced |
|---|---|
| pytest 6.2 to 9 | Any |
| Jest 26 to 30, Vitest 3 to 5 | Of files. Within a file it is the order of the file, or of its seed |
| RSpec 3.13 | Of files. Within a file it is the order of the file, or of its seed |
| PHPUnit 9 to 13, Pest 3 to 5 | None: the order of the suite, or of its seed |
| go test | None: the order of the package, or of its seed |
| cargo test, cargo nextest | None: by name |
| Maven with JUnit 5 | None: the order in which Surefire finds the classes |

Where the order cannot be forced, the search chooses which tests run and leaves the order as it was. That finds the cause of a failure that you saw, but cannot try an order that never ran. In `go test`, `cargo test` and Maven, only tests of the same package, program or module are looked at.

Any other runner works through a command with a place for the tests, and a list of them in the order of the suite:

```sh
ls test/*.bats | testsuspect find --tests - --test test/login.bats bats {}
```

The exit code then tells whether the test failed. With results as JUnit XML, other tests may fail as well:

```sh
testsuspect find --tests list --test t/cart.js npx mocha --reporter xunit --reporter-option output={junit} {}
testsuspect find --tests list --test shop.CartTest --junit build/test-results/test gradle cleanTest test --tests={}
```

### What to know

- To explain a failure of a CI run, use its command with the seed that it printed. Seeds of pytest-randomly, Jest, Vitest, PHPUnit, RSpec and Go are followed.
- Tests run many times and one after the other. A failure that needs two tests at the same time is not found, and the answer says that it did not come back.
- Your files are left alone, but what your tests do they do in every run. Use `--reset` when they leave something in a database or on disk. Processes that it starts in the background are ended before the run, so start a server before testsuspect.
- In Go, a failing test that itself uses `t.Parallel()` usually gets no answer, because Go promises no order for such tests. A run in another order than asked for is done again, and after three of them the whole search ends with an error. `--test` then explains the other failing tests one by one.
- Jest and Vitest choose tests by name only. A test that has the same name in the file of the failing test runs with the other one, and when that decides, both are named.
- A run counts as hung after `--timeout` seconds without output, or without a test that starts or ends, also when it goes on printing.
- After each run, on Ctrl-C and on a hang, everything the command started is ended. A process that moved to a session of its own, such as a Gradle daemon, stays. After `kill -9` of testsuspect itself nothing is ended, and a directory `testsuspect-*` stays in the temporary directory.
- The command is run as it is, without a shell. Put pipes and variables into `sh -c`, and name the runner with `--runner` when the command does not tell, as in `testsuspect find --runner jest npm test --`.

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
