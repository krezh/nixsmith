use super::{act, builds, caches, log, login, push, repos, show};
use crate::access::Access;
use crate::arguments::{Arguments, Command};
use crate::problem::Problem;

/// Returns false if a build that was waited for did not succeed.
pub async fn run(arguments: Arguments) -> Result<bool, Problem> {
    let server = arguments.server.as_deref();
    let access = || Access::find(server);
    match arguments.command {
        Command::Login {
            address,
            no_browser,
        } => login::login(address.as_deref().or(server), !no_browser).await?,
        Command::Logout => login::logout().await?,
        Command::Repos { format } => repos::repos(&access()?, format.json).await?,
        Command::Caches { format } => caches::caches(&access()?, format.json).await?,
        Command::Builds { filter, format } => {
            builds::builds(&access()?, &filter, format.json).await?;
        }
        Command::Show {
            build,
            wait,
            format,
        } => return show::show(&access()?, build, wait, format.json).await,
        Command::Log {
            build,
            output,
            follow,
        } => log::log(&access()?, build, output.as_deref(), follow).await?,
        Command::Start {
            repo,
            reference,
            wait,
            format,
        } => return act::start(&access()?, repo, reference, wait, format.json).await,
        Command::Cancel { build, format } => {
            act::cancel(&access()?, build, format.json).await?;
        }
        Command::Retry {
            build,
            wait,
            format,
        } => return act::retry(&access()?, build, wait, format.json).await,
        Command::Push(arguments) => push::push(&access()?, arguments).await?,
    }
    Ok(true)
}
