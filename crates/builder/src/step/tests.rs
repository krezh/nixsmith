use std::cell::{Cell, RefCell};

use nixsmith_core::LogPart;
use tokio::task::yield_now;

use super::*;

/// Records what happens, and fails what a test wants to fail.
#[derive(Default)]
struct World {
    events: RefCell<Vec<String>>,
    fails: Vec<&'static str>,
    missing: Vec<&'static str>,
    prints: bool,
    running: Cell<usize>,
    most_running: Cell<usize>,
}

impl World {
    fn add(&self, what: &str, path: &StorePath) {
        let name = path.name().trim_end_matches(".drv");
        self.events.borrow_mut().push(format!("{what} {name}"));
    }
}

impl Engine for World {
    async fn fetch(&self, paths: &[StorePath]) -> Result<Vec<StorePath>, EngineError> {
        let missing = paths
            .iter()
            .filter(|path| self.missing.contains(&path.name()));
        Ok(missing.cloned().collect())
    }

    async fn build(
        &self,
        request: BuildRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<Outcome, EngineError> {
        if self.prints {
            log("hello");
        }
        self.running.set(self.running.get() + 1);
        self.most_running
            .set(self.most_running.get().max(self.running.get()));
        yield_now().await;
        self.running.set(self.running.get() - 1);
        let name = request.derivation.name().trim_end_matches(".drv");
        Ok(if self.fails.contains(&name) {
            Outcome::Failed("exit code 1".into())
        } else {
            Outcome::Built
        })
    }
}

impl Reports for World {
    async fn send(&self, event: BuilderEvent) -> Result<(), ServerError> {
        match event {
            BuilderEvent::Started { derivation } => self.add("start", &derivation),
            BuilderEvent::Succeeded { derivation } => self.add("success", &derivation),
            BuilderEvent::Failed { derivation, .. } => self.add("failure", &derivation),
            BuilderEvent::Finished => self.events.borrow_mut().push("finished".into()),
        }
        Ok(())
    }

    async fn send_log(&self, part: LogPart) -> Result<(), ServerError> {
        self.add(part.text.trim_end(), &part.derivation.unwrap());
        Ok(())
    }
}

impl Results for World {
    async fn upload(&self, outputs: &[StorePath]) -> Result<(), UploadError> {
        for output in outputs {
            self.add("upload", output);
        }
        Ok(())
    }
}

fn path(name: &str) -> StorePath {
    format!("{}-{name}", "0".repeat(32)).parse().unwrap()
}

/// Builds a graph written as `name: input input`.
async fn run(world: &World, graph: &[&str], cores: usize) -> Result<Vec<String>, StepError> {
    let derivations: Vec<StepDerivation> = graph
        .iter()
        .map(|line| {
            let (name, inputs) = line.split_once(':').unwrap();
            StepDerivation {
                derivation: path(&format!("{name}.drv")),
                after: inputs
                    .split_whitespace()
                    .map(|i| path(&format!("{i}.drv")))
                    .collect(),
                inputs: inputs.split_whitespace().map(path).collect(),
                outputs: vec![path(name)],
            }
        })
        .collect();
    let recipe = Recipe::read(br#"Derive([],[],[],"","",[],[])"#).unwrap();
    let recipes = derivations
        .iter()
        .map(|d| (d.derivation.clone(), recipe.clone()))
        .collect();
    let step = Step {
        engine: world,
        reports: world,
        results: world,
        derivations: &derivations,
        recipes: &recipes,
        cores,
        log_limit: 1024,
    };
    step.run().await?;
    Ok(world.events.take())
}

#[tokio::test]
async fn results_are_uploaded_before_they_are_reported() {
    let events = run(&World::default(), &["a: lib", "lib:"], 1)
        .await
        .unwrap();
    let expected = [
        "start lib",
        "upload lib",
        "success lib",
        "start a",
        "upload a",
        "success a",
        "finished",
    ];
    assert_eq!(events, expected);
}

#[tokio::test]
async fn a_failure_stops_only_what_needs_it() {
    let world = World {
        fails: vec!["bad"],
        ..World::default()
    };
    let graph = ["bad:", "a: bad good", "b: a", "good:", "c: good"];
    let events = run(&world, &graph, 1).await.unwrap();
    let built: Vec<_> = events.iter().filter(|e| e.starts_with("success")).collect();
    assert_eq!(built, ["success good", "success c"]);
    assert!(events.contains(&"failure bad".into()) && events.last().unwrap() == "finished");
}

#[tokio::test]
async fn independent_builds_run_at_the_same_time() {
    let world = World::default();
    run(&world, &["a:", "b:", "c:", "d:", "e:"], 16)
        .await
        .unwrap();
    assert_eq!(world.most_running.get(), 4);
}

/// Another pod may have better luck, so nothing is reported as failed.
#[tokio::test]
async fn a_missing_input_is_not_the_fault_of_the_build() {
    let world = World {
        missing: vec!["lib"],
        ..World::default()
    };
    let graph = [StepDerivation {
        derivation: path("a.drv"),
        after: vec![],
        inputs: vec![path("lib")],
        outputs: vec![path("a")],
    }];
    let recipe = Recipe::read(br#"Derive([],[],[],"","",[],[])"#).unwrap();
    let step = Step {
        engine: &world,
        reports: &world,
        results: &world,
        derivations: &graph,
        recipes: &HashMap::from([(path("a.drv"), recipe)]),
        cores: 1,
        log_limit: 1024,
    };
    assert!(matches!(step.run().await, Err(StepError::MissingInput(_))));
    assert!(world.events.take().is_empty());
}

#[tokio::test]
async fn a_log_arrives_before_the_result() {
    let world = World {
        prints: true,
        fails: vec!["bad"],
        ..World::default()
    };
    let events = run(&world, &["bad:"], 1).await.unwrap();
    let expected = ["start bad", "hello bad", "failure bad", "finished"];
    assert_eq!(events, expected);
}
