#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod duplicates;
mod jobs;
mod opened;
mod servers;
mod updates;

use crate::{
    core::{Core, Folders, ListedEntry, LocatedScanInfo, TransferKind},
    duplicates::{
        AsideFile, DuplicateGroup, DuplicateParams, DuplicateResults, MatchedFile, SetAsidePlan, SetAsideRequest,
    },
    jobs::Job,
    servers::{Credentials, Server},
    updates::{UpdateInfo, Updates},
};
use arpent_engine::{
    Error, ErrorCode, Location, Result, Target,
    archive::{ArchiveFormat, ArchivePlan},
    dups::Batch,
    ops::{Conflict, TransferCheck},
    scan::{CategoryStat, Contents, FileHit},
    settings::{Settings, Store},
};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_opener::OpenerExt;

type Shared<'a> = State<'a, Arc<Core>>;

/// The engine blocks: it never runs on the threads of the interface.
async fn away<T: Send + 'static>(
    core: &Shared<'_>,
    work: impl FnOnce(Arc<Core>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(core))
        .await
        .unwrap_or_else(|_| Err(Error::new(ErrorCode::Io, "internal error, see the log")))
}

#[tauri::command]
async fn local_locations(core: Shared<'_>) -> Result<Vec<Location>> {
    away(&core, |c| Ok(c.local_locations())).await
}
#[tauri::command]
async fn servers(core: Shared<'_>) -> Result<Vec<Server>> {
    away(&core, |c| Ok(c.servers.list())).await
}
#[tauri::command]
async fn discover(core: Shared<'_>) -> Result<()> {
    away(&core, |c| c.servers.discover()).await
}
#[tauri::command]
async fn add_server(core: Shared<'_>, address: String) -> Result<Server> {
    away(&core, move |c| c.servers.add(&address)).await
}
#[tauri::command]
async fn connect_server(core: Shared<'_>, id: String, credentials: Option<Credentials>) -> Result<Server> {
    away(&core, move |c| c.servers.connect(&id, credentials)).await
}
#[tauri::command]
async fn forget_server(core: Shared<'_>, id: String) -> Result<()> {
    away(&core, move |c| c.forget_server(&id)).await
}
#[tauri::command]
async fn list(core: Shared<'_>, target: Target) -> Result<Vec<ListedEntry>> {
    away(&core, move |c| c.list(&target)).await
}
#[tauri::command]
async fn create_dir(core: Shared<'_>, parent: Target, name: String) -> Result<()> {
    away(&core, move |c| c.create_dir(&parent, &name)).await
}
#[tauri::command]
async fn rename(core: Shared<'_>, target: Target, new_name: String) -> Result<()> {
    away(&core, move |c| c.rename(&target, &new_name)).await
}
#[tauri::command]
async fn open_file(core: Shared<'_>, target: Target) -> Result<()> {
    away(&core, move |c| c.open_file(target)).await
}
#[tauri::command]
async fn reveal_in_system(app: AppHandle, core: Shared<'_>, target: Target) -> Result<()> {
    away(&core, move |c| {
        let path = c.local_path(&target)?;
        app.opener().reveal_item_in_dir(path).map_err(|e| Error::new(ErrorCode::Io, e.to_string()))
    })
    .await
}
#[tauri::command]
async fn start_scan(core: Shared<'_>, location: String) -> Result<u64> {
    away(&core, move |c| c.start_scan(&location)).await
}
#[tauri::command]
async fn scan_info(core: Shared<'_>, location: String) -> Result<Option<LocatedScanInfo>> {
    away(&core, move |c| Ok(c.scan_info(&location))).await
}
#[tauri::command]
async fn contents(core: Shared<'_>, target: Target) -> Result<Contents> {
    away(&core, move |c| c.contents(&target)).await
}
#[tauri::command]
async fn top_files(core: Shared<'_>, target: Target, count: usize) -> Result<Vec<FileHit>> {
    away(&core, move |c| c.top_files(&target, count)).await
}
#[tauri::command]
async fn categories(core: Shared<'_>, target: Target) -> Result<Vec<CategoryStat>> {
    away(&core, move |c| c.categories(&target)).await
}
#[tauri::command]
async fn check_transfer(
    core: Shared<'_>,
    kind: TransferKind,
    sources: Vec<Target>,
    destination: Target,
) -> Result<TransferCheck> {
    away(&core, move |c| c.check_transfer(kind, &sources, &destination)).await
}
#[tauri::command]
async fn start_transfer(
    core: Shared<'_>,
    kind: TransferKind,
    sources: Vec<Target>,
    destination: Target,
    conflict: Conflict,
) -> Result<u64> {
    away(&core, move |c| c.start_transfer(kind, sources, destination, conflict)).await
}
#[tauri::command]
async fn start_delete(core: Shared<'_>, targets: Vec<Target>, permanent: bool) -> Result<u64> {
    away(&core, move |c| c.start_delete(targets, permanent)).await
}
#[tauri::command]
async fn plan_archive(core: Shared<'_>, target: Target) -> Result<ArchivePlan> {
    away(&core, move |c| c.plan_archive(&target)).await
}
#[tauri::command]
async fn start_archive(core: Shared<'_>, target: Target, name: String, format: ArchiveFormat) -> Result<u64> {
    away(&core, move |c| c.start_archive(target, name, format)).await
}
#[tauri::command]
async fn delete_archive_source(core: Shared<'_>, job_id: u64) -> Result<u64> {
    away(&core, move |c| c.delete_archive_source(job_id)).await
}
#[tauri::command]
fn jobs(core: Shared<'_>) -> Vec<Job> {
    core.jobs.list()
}
#[tauri::command]
fn cancel_job(core: Shared<'_>, id: u64) {
    core.jobs.cancel(id)
}
#[tauri::command]
fn dismiss_job(core: Shared<'_>, id: u64) {
    core.jobs.dismiss(id)
}
#[tauri::command]
async fn start_duplicates(core: Shared<'_>, params: DuplicateParams) -> Result<u64> {
    away(&core, move |c| c.start_duplicates(params)).await
}
#[tauri::command]
async fn duplicates(core: Shared<'_>) -> Result<Option<DuplicateResults>> {
    away(&core, |c| Ok(c.duplicates())).await
}
#[tauri::command]
async fn duplicate_groups(core: Shared<'_>, search: u64, from: usize, count: usize) -> Result<Vec<DuplicateGroup>> {
    away(&core, move |c| c.duplicate_groups(search, from, count)).await
}
#[tauri::command]
async fn pair_files(core: Shared<'_>, search: u64, pair: u32, from: usize, count: usize) -> Result<Vec<MatchedFile>> {
    away(&core, move |c| c.pair_files(search, pair, from, count)).await
}
#[tauri::command]
async fn plan_set_aside(core: Shared<'_>, request: SetAsideRequest) -> Result<SetAsidePlan> {
    away(&core, move |c| c.plan_set_aside(&request)).await
}
#[tauri::command]
async fn set_aside(core: Shared<'_>, request: SetAsideRequest) -> Result<u64> {
    away(&core, move |c| c.set_aside(&request)).await
}
#[tauri::command]
async fn aside_batches(core: Shared<'_>) -> Result<Vec<Batch>> {
    away(&core, |c| Ok(c.aside_batches())).await
}
#[tauri::command]
async fn aside_files(core: Shared<'_>, id: String, from: usize, count: usize) -> Result<Vec<AsideFile>> {
    away(&core, move |c| c.aside_files(&id, from, count)).await
}
#[tauri::command]
async fn restore_aside(core: Shared<'_>, id: String) -> Result<u64> {
    away(&core, move |c| c.restore_aside(id)).await
}
#[tauri::command]
async fn empty_aside(core: Shared<'_>, id: String) -> Result<u64> {
    away(&core, move |c| c.empty_aside(id)).await
}
#[tauri::command]
async fn forget_aside(core: Shared<'_>, id: String) -> Result<()> {
    away(&core, move |c| c.forget_aside(&id)).await
}
#[derive(serde::Serialize)]
struct About {
    version: String,
}

#[tauri::command]
fn about(app: AppHandle) -> About {
    About { version: app.package_info().version.to_string() }
}

/// The only places that the interface can open outside: it never sends an address.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Link {
    Omniatek,
    Source,
    Issues,
    Download,
    Components,
}

#[tauri::command]
fn open_link(app: AppHandle, link: Link) -> Result<()> {
    const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
    let failed = |e: String| Error::new(ErrorCode::Io, e);
    let opened = match link {
        Link::Omniatek => app.opener().open_url("https://omniatek.fr", None::<&str>),
        Link::Source => app.opener().open_url(SOURCE, None::<&str>),
        Link::Issues => app.opener().open_url(format!("{SOURCE}/issues"), None::<&str>),
        Link::Download => app.opener().open_url(format!("{SOURCE}/releases/latest"), None::<&str>),
        Link::Components => {
            let file = app.path().resolve("THIRD-PARTY-LICENSES.txt", tauri::path::BaseDirectory::Resource);
            let file = file.map_err(|e| failed(e.to_string()))?;
            app.opener().open_path(file.to_string_lossy(), None::<&str>)
        }
    };
    opened.map_err(|e| failed(e.to_string()))
}

#[tauri::command]
fn settings(core: Shared<'_>) -> Settings {
    core.servers.settings()
}
#[tauri::command]
async fn save_settings(core: Shared<'_>, settings: Settings) -> Result<()> {
    away(&core, move |c| c.servers.save_settings(settings)).await
}
#[tauri::command]
async fn check_update(
    app: AppHandle,
    core: Shared<'_>,
    updates: State<'_, Updates>,
    asked: bool,
) -> Result<Option<UpdateInfo>> {
    updates.check(&app, &core, asked).await
}
#[tauri::command]
async fn install_update(app: AppHandle, core: Shared<'_>, updates: State<'_, Updates>) -> Result<()> {
    updates.install(&app, &core).await
}
#[tauri::command]
fn cancel_update(updates: State<'_, Updates>) {
    updates.cancel()
}
#[tauri::command]
fn put_off_update(updates: State<'_, Updates>, version: String) {
    updates.put_off(version)
}
/// Asked by the user after the warning about running jobs.
#[tauri::command]
async fn quit(app: AppHandle, core: Shared<'_>) -> Result<()> {
    away(&core, |c| {
        c.close();
        Ok(())
    })
    .await?;
    app.exit(0);
    Ok(())
}

fn main() {
    tauri::Builder::default()
        // Two instances would write the same scans and settings.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let paths = app.path();
            let folders = Folders { data: paths.app_local_data_dir()?, cache: paths.app_cache_dir()? };
            let last_check = folders.data.join("updates.json");
            let settings = Store::open(paths.app_config_dir()?);
            let handle = || app.handle().clone();
            let (on_job, on_servers, on_duplicates, opener) = (handle(), handle(), handle(), handle());
            app.manage(Core::new(
                settings,
                folders,
                move |job| drop(on_job.emit("job", job)),
                move |servers| drop(on_servers.emit("servers", servers)),
                move || drop(on_duplicates.emit("duplicates", ())),
                move |path| {
                    opener
                        .opener()
                        .open_path(path.to_string_lossy(), None::<&str>)
                        .map_err(|e| Error::new(ErrorCode::Io, e.to_string()))
                },
            ));
            // After the core, which creates the folder.
            app.manage(Updates::new(last_check));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let core = window.state::<Arc<Core>>();
                match core.jobs.running() {
                    0 => core.close(),
                    running => {
                        api.prevent_close();
                        let _ = window.emit("closing", running);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            local_locations,
            servers,
            discover,
            add_server,
            connect_server,
            forget_server,
            list,
            create_dir,
            rename,
            open_file,
            reveal_in_system,
            start_scan,
            scan_info,
            contents,
            top_files,
            categories,
            check_transfer,
            start_transfer,
            start_delete,
            plan_archive,
            start_archive,
            delete_archive_source,
            start_duplicates,
            duplicates,
            duplicate_groups,
            pair_files,
            plan_set_aside,
            set_aside,
            aside_batches,
            aside_files,
            restore_aside,
            empty_aside,
            forget_aside,
            jobs,
            cancel_job,
            dismiss_job,
            about,
            open_link,
            check_update,
            install_update,
            cancel_update,
            put_off_update,
            settings,
            save_settings,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("Arpent could not start");
}
