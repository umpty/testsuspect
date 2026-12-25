# Brief

| Field | Value |
|---|---|
| Size | tool |
| Blueprint | [cli.md](https://github.com/umpty/handbook/blob/main/blueprints/cli.md) |
| Stack | rust |
| Owner | ssl |

## Problem

A test passes alone and fails in the suite, or the other way round, because another test leaves something behind: a global, an environment variable, a file, a row in a database. The failing test has nothing to do with the cause, and the cause passes. Finding it by hand means running parts of the suite again and again. It gets worse when the failure shows in some runs only: a search that trusts each run ends at a test that has nothing to do with it, and somebody spends a day on it.

## Users

Developers with a test suite and a failure that they cannot explain, on their own machine or with the order of a failed CI run. They know their test runner and not much about its options for order.

## Prior art

The free tools were run in containers on generated suites with a known cause: one polluter, two that only fail together, a cleaner in between, a polluter that shows in 60 percent of the runs, and a test that fails at random in half of them.

| Tool | Used or read | Gets right | Gets wrong | We take |
|---|---|---|---|---|
| detect-test-pollution 1.2, pytest | Used | Few runs. A plugin forces the order and the user changes nothing | Ends with a stack trace when two tests are needed, and in 9 of 12 suites with a failure that shows in 60 percent of the runs. Blamed an innocent test in 1 of 12 random suites | A plugin of our own that sets the order |
| `rspec --bisect` 3.13 | Used | Built in, prints a command with the arguments of RSpec | With a failure that shows in 60 percent of the runs, 2 of 4 answers named tests that have nothing to do with it | A command of the runner itself as the answer |
| find-polluter 1, Jest and Vitest | Used | Says so when the failure is not certain, and names nobody | Gives up there. One file only | To say what cannot be told |
| polluter, who-broke-my-test, Vitest | Read, their manuals | Fixed order through a sequencer, several polluters | Vitest only. Repeats a fixed number of times | The sequencer |
| iDFlakies, Maven and Gradle | Read, its manual | Finds order dependent tests through random orders | Java only, changes the build file, does not name the polluter | Random orders when nothing fails |
| JS-TOD, Jest | Read, its manual | Reorders tests within a file | Rewrites the test files, does not name the polluter | |
| pest-plugin-bisect, minitest-bisect | Read, their manuals | Start from the seed of a failed run | One runner each, and a failure has to be certain | To follow a seed |

## What makes this one worth using

1. It is right when the failure is not certain. Every step weighs all runs so far, and a test is named only when fresh runs with it and without it differ by more than chance explains. A test that fails at random is called that, with the number of runs, and nobody is blamed.
2. One tool for ten runners, and a general mode for any other, with the same answer: the smallest set of tests, in order, and one command that shows it, tried before it is printed.
3. It finds more than one polluter: two that only work together, what a failing test needs to pass, a file that does it by being loaded, and something that stays on disk between runs.

## Stack

Rust ([stack.md](https://github.com/umpty/handbook/blob/main/stack.md), step 3): it ships as one binary to people who use Python, JavaScript, PHP, Ruby, Go or Rust, and none of them has the runtime of the others. The parts that run inside a test runner are written in its own language, are part of the binary and are put into a temporary directory for the run.

## Scope

- `testsuspect find <command>` runs the suite and explains every test that fails, or one test that is named, as text or JSON.
- pytest, Jest, Vitest, PHPUnit, Pest, RSpec, `go test`, `cargo test`, `cargo nextest` and Maven, and any other runner through a command with a place for the tests.
- Random orders when nothing fails, a command that puts things back before each run, and limits on runs and time.
- `testsuspect run` runs chosen tests in a given order, for runners that cannot do so themselves.

## Non goals

- Telling what a test leaves behind, or repairing it.
- Watching a CI over time, a database of flaky tests, or a service.
- Runs at the same time. They would disturb each other through the same files and databases that are under suspicion.
- Tests that disturb each other only while they run at the same time. That is said, and not searched.

## How far the order can be forced

| Runner | Which tests run | Their order |
|---|---|---|
| pytest | Any | Any, through a plugin |
| Jest, Vitest | Any, by file and full name | Files in any order, through a sequencer. Within a file the order of the file, or that of a seed |
| RSpec | Any, by id | Files in any order. Within a file the order of the file, or that of a seed |
| PHPUnit, Pest | Any, by filter | That of the suite, or that of a seed |
| go test | Any, by pattern | That of the package, or that of a seed. Parallel tests come after the others |
| cargo test | Any, by name | By name, one after the other |
| cargo nextest | Any, by program and name | By program and name, each test in a process of its own |
| Maven | Any class or method of JUnit | The order in which Surefire finds the classes |

A search only needs a part of the tests in the order that failed, so a fixed order is enough. What was really run is compared with what was asked for in every run, and a run in another order is done again. When three runs in a row do not keep the order, that is an error.

## Updates

One command installs and updates it on Linux and macOS, with the umpty installer or Homebrew. Nothing is stored between runs, so there is nothing to migrate.

## Budgets

| Budget | Target | Measured by |
|---|---|---|
| Start, 99th percentile of 200 runs of `--version` | under 50 ms | `benches/overhead.rs` |
| Own time for each run of a command | under 25 ms | `benches/overhead.rs` |
| Runs for one certain polluter among 1000 tests | at most 7 more than a plain bisection, with fewer executed tests | `benches/search.rs` |
| Innocent tests blamed | under 1 in 100 for every kind of suite | `benches/search.rs` |

## Entry points

| Input | Defended against |
|---|---|
| Arguments | The command is run as a list of words, never through a shell. Only `--reset` is a shell script, because that is what it is for |
| The command of the user | It has the rights of the user and is trusted like in a terminal. It gets a process group of its own. After every run, on Ctrl-C and on a hang, all of the group is ended, first with a signal it can handle. A process that starts a session of its own is out of reach |
| Names of tests | Any text. Passed as single arguments, escaped in patterns, quoted in the command that is printed for sh, bash, zsh and fish, with control characters for bash and zsh only, and control characters are shown as escapes |
| Reports and output of a runner | Read as text, with lines that are cut off or not understood left out. At most 2 GiB of output and 256 MiB for one XML file. XML without document types |
| Temporary files | A directory with a random name that only the user can read, removed at the end, also after a signal |

## Choices

- **Probabilities instead of a fixed number of repeats.** The search keeps a probability for each test, together with the rate at which the failure shows. A run changes both. When the failure is certain this is a bisection. When it is not, more runs are spent where they tell the most, and nothing has to be set by the user.
- **No answer is an answer.** The proof uses fresh runs only, because the run that led to a test says nothing about it any more. It asks for evidence of 150 to 1, and on Ctrl-C or at the limit what is known so far is told.
- **The runs with and without the cause come in a random order**, the same one every time. Some runners start with what failed last time, as Gradle does, and runs that always follow each other the same way made a wrong pair out of that.
- **What stays on disk is never ruled out without `--reset`.** The run of the suite comes first and can leave it behind, and then a test that fails alone says nothing about the other tests. In the general mode the test runs alone first, which shows it.
- **The first half that is tried is what shares a file or a process with the failing test.** It holds the cause more often, and it is quick to run.
- **The runner is asked, not parsed, where it can be.** pytest, Jest, Vitest and RSpec load a small plugin that reports each test as it starts and ends, so that a crash and a hang have a name. The others have a report of their own that is written during the run. Only `cargo test` is read from its text.
- **The command to show it is run before it is printed**, with the report of the runner, because an exit code is also wrong for a file that does not exist. When a project reorders its own tests, as pytest does with its own suite, the command of the runner does not show the failure, and `testsuspect run` is printed instead.

## Checked against known cases

- pytest at `7f50c521b`, issue 9708, 3052 tests: the same polluter that its author found. It is slower than detect-test-pollution there, 4:12 and 3:51 minutes in two runs against 2:28 and 3:21, because it first runs the suite of the user in its own order, where the test passes, and then again with the test last.
- From the public list of order dependent tests IDoFT: freezegun, mdutils, base10, engfmt and pyeventdispatcher, with the tests that the list names. For freezegun loading `tests/test_utils.py` is the cause, and running it by hand after each test of that file and of three others confirms it.
- Found in random orders, and confirmed in the source: `TestHandleExitCoder_Custom` of urfave/cli fails after `TestHandleExitCoder_MultiErrorWithFormat`, which replaces a global writer and does not put it back.

## Deviations

- **No Windows build.** See [CONTRIBUTING.md](../CONTRIBUTING.md).

## Done

- On generated suites the cause is found, or the answer says that it is not certain, for every kind in the prior art study, a hang and a crash included, and with every runner.
- Known order dependent tests of open source projects are explained correctly.
- The number of runs and of executed tests is measured next to a plain bisection.
- The printed command was run, and showed the failure, before it is printed.
- Ctrl-C leaves no process and no file behind, also with a runner that ignores the signal.
- Every option, exit code and JSON field is documented and tested.
