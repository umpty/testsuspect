import json
import os
import random

REPORT = os.environ.get("TESTSUSPECT_REPORT")
TESTS = os.environ.get("TESTSUSPECT_TESTS")
PART = TESTS or os.environ.get("TESTSUSPECT_PART")
SHUFFLE = os.environ.get("TESTSUSPECT_SHUFFLE")
SEED = os.environ.get("TESTSUSPECT_SEED")
WORKER = os.environ.get("PYTEST_XDIST_WORKER", "")

reports_here = bool(WORKER)
outcomes = {}


def write(**event):
    if REPORT:
        with open(REPORT, "a", encoding="utf-8") as report:
            report.write(json.dumps(event) + "\n")


def split(nodeid):
    file, _, name = nodeid.partition("::")
    return {"file": file, "name": name}


def chosen():
    with open(TESTS, encoding="utf-8") as tests:
        return json.load(tests)


def tryfirst(hook):
    hook.tryfirst = True
    return hook


def trylast(hook):
    hook.trylast = True
    return hook


@tryfirst
def pytest_load_initial_conftests(early_config):
    if PART and hasattr(early_config.known_args_namespace, "cov_source"):
        early_config.known_args_namespace.cov_source = []


@tryfirst
def pytest_cmdline_main(config):
    option = config.option
    if PART:
        for name in ("xmlpath", "htmlpath"):
            if hasattr(option, name):
                setattr(option, name, None)
    if TESTS or SHUFFLE:
        for name, value in (
            ("numprocesses", 0),
            ("dist", "no"),
            ("tx", []),
            ("maxfail", 0),
            ("reruns", 0),
            ("lf", False),
            ("failedfirst", False),
            ("newfirst", False),
            ("stepwise", False),
            ("stepwise_skip", False),
        ):
            if hasattr(option, name):
                setattr(option, name, value)
        if SEED and hasattr(option, "randomly_seed"):
            option.randomly_seed = int(SEED)


@trylast
def pytest_configure(config):
    global reports_here
    if WORKER:
        return
    reports_here = getattr(config.option, "dist", "no") == "no"
    seed = getattr(config.option, "randomly_seed", None)
    given = [str(argument) for argument in config.invocation_params.args]
    write(
        event="info",
        seed=str(seed) if isinstance(seed, int) else None,
        paths=[path for path in map(str, config.args) if path in given],
        root=os.path.relpath(str(config.rootdir)),
        parallel=not reports_here or bool(getattr(config.option, "numprocesses", None)),
    )
    if TESTS:
        files = dict.fromkeys(test["file"] for test in chosen())
        config.args = [os.path.join(str(config.rootdir), file) for file in files]


@trylast
def pytest_collection_modifyitems(items):
    if TESTS:
        by_id = {}
        for item in items:
            by_id.setdefault(item.nodeid, item)
        names = [test["file"] + ("::" + test["name"] if test["name"] else "") for test in chosen()]
        items[:] = [by_id[name] for name in names if name in by_id]
    elif SHUFFLE:
        shuffled = random.Random(int(SHUFFLE))
        files = {}
        for item in items:
            files.setdefault(split(item.nodeid)["file"], []).append(item)
        groups = list(files.values())
        shuffled.shuffle(groups)
        for group in groups:
            shuffled.shuffle(group)
        items[:] = [item for group in groups for item in group]


def pytest_collectreport(report):
    if report.failed and not WORKER:
        write(event="problem", message="cannot load %s\n%s" % (report.nodeid, str(report.longrepr)[:4000]))


def pytest_runtest_logstart(nodeid):
    if reports_here:
        write(event="start", worker=WORKER, **split(nodeid))


def pytest_runtest_logreport(report):
    if not reports_here:
        return
    result = "failed" if report.failed else "skipped" if report.skipped else "passed"
    if hasattr(report, "wasxfail"):
        result = "passed"
    message = None
    if result == "failed":
        crash = getattr(report.longrepr, "reprcrash", None)
        message = str(crash.message if crash else report.longrepr)[:2000]
    worst = outcomes.get(report.nodeid)
    if worst is None or worst[0] == "passed" and result != "passed" or worst[0] != "failed" and result == "failed":
        outcomes[report.nodeid] = worst = (result, message)
    if report.when == "teardown":
        del outcomes[report.nodeid]
        write(event="result", worker=WORKER, result=worst[0], message=worst[1], **split(report.nodeid))
