use crate::common::Project;

/// Stands in for Maven, which cannot run without a network. Writes the reports that
/// Surefire 3.5 writes, class by class, for what `-Dtest` chooses. The real one was tried
/// by hand.
const MAVEN: &str = r#"#!/bin/sh
chosen=
for word in "$@"; do
  case $word in -Dtest=*) chosen=${word#-Dtest=} ;; esac
done
dirty=
status=0
for class in b.Zero b.Pollutes a.Fine a.Victim; do
  want=
  for one in $(echo "${chosen:-$class}" | tr , ' '); do
    [ "${one%%#*}" = $class ] && want=$one
  done
  [ -n "$want" ] || continue
  methods=one+two
  case $want in *#*) methods=${want#*#} ;; esac
  mkdir -p core/target/surefire-reports
  {
    echo "<testsuite name='$class'>"
    for method in $(echo $methods | tr + ' '); do
      [ $class$method = b.Pollutestwo ] && dirty=1
      if [ $class$method = a.Victimone ] && [ -n "$dirty" ]; then
        status=1
        echo "<testcase name='one(int)[1]' classname='$class'/><testcase name='one(int)[2]' classname='$class'><failure message='is dirty'/></testcase>"
      else
        echo "<testcase name='$method' classname='$class'/>"
      fi
    done
    echo "<testcase name='off' classname='$class'><skipped/></testcase></testsuite>"
  } > core/target/surefire-reports/TEST-$class.xml
  sleep 0.01
done
[ -z "$CHECKSTYLE" ] || status=1
exit $status
"#;

#[test]
fn maven_shows_a_polluter_in_the_module() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new(&[
        ("mvnw", MAVEN),
        ("pom.xml", "<project/>"),
        ("core/pom.xml", "<project/>"),
        (
            "core/target/surefire-reports/TEST-old.xml",
            "<testsuite><testcase name='old' classname='old'><failure/></testcase></testsuite>",
        ),
    ]);
    let permissions = PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(project.path("mvnw"), permissions).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut other = project.command(&["find", "./mvnw", "verify", "-Dtest=a.Fine"]);
    let output = other.env("CHECKSTYLE", "1").output().unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(3), "{errors}");
    assert!(
        errors.contains("exit code 1, but none of its 2 tests did"),
        "{errors}"
    );
    let found = project.find(&["./mvnw", "-B", "test"]);
    assert_eq!(
        found.lines(),
        ["core:a.Victim#one failed: caused, core:b.Pollutes#two"]
    );
    assert_eq!(found.document["tests"], 8);
    assert_eq!(found.finding()["message"], "is dirty");
    assert_eq!(
        found.command(),
        [
            "./mvnw",
            "-B",
            "test",
            "-pl",
            "core",
            "-am",
            "-Dsurefire.failIfNoSpecifiedTests=false",
            "-Dtest=b.Pollutes#two,a.Victim#one"
        ]
    );
}
