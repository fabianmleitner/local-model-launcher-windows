use crate::core::model::LocalModel;
use crate::core::settings::{AppPaths, GpuOffloadMode};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const MODEL_ID: &str = "local";
pub const HOST: &str = "127.0.0.1";
const MAX_LOG_LINES: usize = 500;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn max_output_tokens(context_size: usize) -> usize {
    (context_size / 2).clamp(1024, 8192)
}

pub fn base_url(port: u16) -> String {
    format!("http://{HOST}:{port}/v1")
}

pub fn health_url(port: u16) -> String {
    format!("http://{HOST}:{port}/health")
}

pub fn is_port_available(port: u16) -> bool {
    TcpListener::bind((HOST, port)).is_ok()
}

/// Locates `llama-server.exe` in order of precedence:
/// 1. User-configured custom path
/// 2. `<exe_dir>\helpers\llama\llama-server.exe`
/// 3. `<exe_dir>\llama-server.exe`
/// 4. `<cwd>\Vendor\llama\llama-server.exe`
/// 5. `%APPDATA%\LocalStarter\helpers\llama\llama-server.exe`
/// 6. System `PATH`
pub fn find_llama_server(custom_path: Option<&str>) -> Option<PathBuf> {
    if let Some(custom) = custom_path {
        let p = PathBuf::from(custom.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("helpers").join("llama").join("llama-server.exe"));
            candidates.push(dir.join("Vendor").join("llama").join("llama-server.exe"));
            candidates.push(dir.join("llama-server.exe"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("Vendor").join("llama").join("llama-server.exe"));
        candidates.push(cwd.join("helpers").join("llama").join("llama-server.exe"));
    }
    candidates.push(
        AppPaths::support_dir()
            .join("helpers")
            .join("llama")
            .join("llama-server.exe"),
    );

    for candidate in candidates {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("llama-server.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub fn build_llama_args(
    model: &LocalModel,
    port: u16,
    context_size: usize,
    gpu_offload: GpuOffloadMode,
) -> Vec<String> {
    let mut args = vec![
        "--model".into(),
        model.path.to_string_lossy().into_owned(),
        "--host".into(),
        HOST.into(),
        "--port".into(),
        port.to_string(),
        "--ctx-size".into(),
        context_size.to_string(),
        "--alias".into(),
        MODEL_ID.into(),
        "--parallel".into(),
        "1".into(),
        "--n-gpu-layers".into(),
        gpu_offload.cli_value().into(),
        "--flash-attn".into(),
        "on".into(),
        "--cache-type-k".into(),
        "q8_0".into(),
        "--cache-type-v".into(),
        "q8_0".into(),
        "--batch-size".into(),
        "2048".into(),
        "--ubatch-size".into(),
        "512".into(),
        "--no-warmup".into(),
        "--jinja".into(),
        "--context-shift".into(),
        "--offline".into(),
        "--no-ui".into(),
    ];

    match gpu_offload {
        GpuOffloadMode::Auto => {
            // Pack as many layers as possible into VRAM (only 256 MiB headroom) before
            // overflowing remaining layers to system RAM.
            args.push("--fit".into());
            args.push("on".into());
            args.push("--fit-target".into());
            args.push("256".into());
        }
        GpuOffloadMode::AllGpu => {
            // Force 100% of layers onto GPU VRAM and disable mmap (--load-mode none) so
            // Windows does not keep a duplicate multi-GB copy resident in system RAM.
            args.push("--fit".into());
            args.push("off".into());
            args.push("--load-mode".into());
            args.push("none".into());
        }
        GpuOffloadMode::CpuOnly => {}
    }

    args
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineRecord {
    pub pid: u32,
    pub executable_path: String,
    pub port: u16,
}

pub fn save_engine_record(record: &EngineRecord, path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(record) {
        let _ = fs::write(path, json);
    }
}

pub fn remove_engine_record(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Cleans up a stale `llama-server.exe` left behind by a previous hard crash,
/// verifying that the PID still belongs to the recorded executable path.
pub fn terminate_stale_helper(record_path: &Path) {
    let Ok(data) = fs::read_to_string(record_path) else {
        return;
    };
    remove_engine_record(record_path);
    let Ok(record) = serde_json::from_str::<EngineRecord>(&data) else {
        return;
    };

    #[cfg(windows)]
    {
        if let Some(actual_path) = windows_process_exe_path(record.pid) {
            if actual_path.eq_ignore_ascii_case(&record.executable_path) {
                windows_terminate_pid(record.pid);
            }
        }
    }
}

#[cfg(windows)]
fn windows_process_exe_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 4096];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(windows)]
fn windows_terminate_pid(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !handle.is_null() {
            TerminateProcess(handle, 1);
            CloseHandle(handle);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Stopped,
    Loading {
        model_id: String,
        port: u16,
        context_size: usize,
    },
    Running {
        model_id: String,
        port: u16,
        context_size: usize,
    },
    Error(String),
}

#[cfg(windows)]
fn create_kill_on_close_job() -> Option<isize> {
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(job);
            return None;
        }
        Some(job as isize)
    }
}

#[cfg(windows)]
fn assign_child_to_job(job_raw: Option<isize>, child: &Child) {
    let Some(job) = job_raw else {
        return;
    };
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    unsafe {
        AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
    }
}

pub struct EngineController {
    status: Arc<Mutex<EngineStatus>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    child: Arc<Mutex<Option<Child>>>,
    cancel_flag: Mutex<Arc<AtomicBool>>,
    #[cfg(windows)]
    job_handle: Option<isize>,
}

impl Default for EngineController {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineController {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(EngineStatus::Stopped)),
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES))),
            child: Arc::new(Mutex::new(None)),
            cancel_flag: Mutex::new(Arc::new(AtomicBool::new(false))),
            #[cfg(windows)]
            job_handle: create_kill_on_close_job(),
        }
    }

    pub fn status(&self) -> EngineStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn log_len(&self) -> usize {
        self.logs.lock().unwrap().len()
    }

    pub fn log_text(&self) -> String {
        let logs = self.logs.lock().unwrap();
        logs.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    pub fn append_log(&self, line: String) {
        let mut logs = self.logs.lock().unwrap();
        if logs.len() >= MAX_LOG_LINES {
            logs.pop_front();
        }
        logs.push_back(line);
    }

    pub fn start(
        &self,
        model: LocalModel,
        port: u16,
        context_size: usize,
        gpu_offload: GpuOffloadMode,
        custom_llama_path: Option<String>,
    ) {
        self.stop();

        let Some(helper_exe) = find_llama_server(custom_llama_path.as_deref()) else {
            *self.status.lock().unwrap() = EngineStatus::Error(
                "llama-server.exe not found. Run scripts/bootstrap-llama.ps1 or set path in Settings."
                    .to_string(),
            );
            return;
        };

        if !is_port_available(port) {
            *self.status.lock().unwrap() = EngineStatus::Error(format!(
                "Port {port} is already in use on {HOST}. Change the port in Settings."
            ));
            return;
        }

        self.logs.lock().unwrap().clear();
        let cancel_arc = Arc::new(AtomicBool::new(false));
        *self.cancel_flag.lock().unwrap() = cancel_arc.clone();
        *self.status.lock().unwrap() = EngineStatus::Loading {
            model_id: model.id.clone(),
            port,
            context_size,
        };

        let args = build_llama_args(&model, port, context_size, gpu_offload);
        self.append_log(format!(
            "> {} {}",
            helper_exe.display(),
            args.join(" ")
        ));

        let mut cmd = Command::new(&helper_exe);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(dir) = helper_exe.parent() {
            cmd.current_dir(dir);
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                *self.status.lock().unwrap() =
                    EngineStatus::Error(format!("Failed to launch llama-server: {e}"));
                return;
            }
        };

        // Bind llama-server.exe to a KILL_ON_JOB_CLOSE Job Object so Windows guarantees
        // the model process terminates immediately whenever LocalModelLauncher exits.
        #[cfg(windows)]
        assign_child_to_job(self.job_handle, &child);

        let pid = child.id();
        save_engine_record(
            &EngineRecord {
                pid,
                executable_path: helper_exe.to_string_lossy().into_owned(),
                port,
            },
            &AppPaths::engine_record_path(),
        );

        // Prepare engine.log file
        let log_path = AppPaths::log_path();
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let log_file = Arc::new(Mutex::new(
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&log_path)
                .ok(),
        ));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, self.logs.clone(), log_file.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, self.logs.clone(), log_file.clone());
        }

        *self.child.lock().unwrap() = Some(child);

        // Readiness probe + process monitor thread
        let status_arc = self.status.clone();
        let child_arc = self.child.clone();
        let model_id = model.id.clone();

        thread::spawn(move || {
            let url = health_url(port);
            let agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(2)))
                .build()
                .new_agent();

            let mut ready = false;
            loop {
                if cancel_arc.load(Ordering::SeqCst) {
                    return;
                }

                // Check if process exited prematurely (single lock acquisition)
                let exited = {
                    let mut guard = child_arc.lock().unwrap();
                    if let Some(ref mut c) = *guard {
                        match c.try_wait() {
                            Ok(Some(code)) => {
                                *guard = None;
                                Some(code)
                            }
                            _ => None,
                        }
                    } else {
                        return;
                    }
                };

                if let Some(code) = exited {
                    remove_engine_record(&AppPaths::engine_record_path());
                    if !cancel_arc.load(Ordering::SeqCst) {
                        *status_arc.lock().unwrap() = EngineStatus::Error(format!(
                            "Engine exited unexpectedly ({code}). Check Log for details."
                        ));
                    }
                    return;
                }

                if !ready {
                    if let Ok(resp) = agent.get(&url).call() {
                        if resp.status() == 200 {
                            ready = true;
                            if !cancel_arc.load(Ordering::SeqCst) {
                                *status_arc.lock().unwrap() = EngineStatus::Running {
                                    model_id: model_id.clone(),
                                    port,
                                    context_size,
                                };
                            }
                        }
                    }
                }

                thread::sleep(Duration::from_millis(if ready { 750 } else { 150 }));
            }
        });
    }

    pub fn stop(&self) {
        self.cancel_flag.lock().unwrap().store(true, Ordering::SeqCst);
        let mut guard = self.child.lock().unwrap();
        if let Some(mut c) = guard.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        remove_engine_record(&AppPaths::engine_record_path());
        *self.status.lock().unwrap() = EngineStatus::Stopped;
    }
}

impl Drop for EngineController {
    fn drop(&mut self) {
        self.stop();
        #[cfg(windows)]
        if let Some(job) = self.job_handle.take() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job as _);
            }
        }
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    logs: Arc<Mutex<VecDeque<String>>>,
    log_file: Arc<Mutex<Option<fs::File>>>,
) {
    thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            if let Ok(mut f_guard) = log_file.lock() {
                if let Some(ref mut file) = *f_guard {
                    let _ = writeln!(file, "{line}");
                }
            }
            if let Ok(mut l_guard) = logs.lock() {
                if l_guard.len() >= MAX_LOG_LINES {
                    l_guard.pop_front();
                }
                l_guard.push_back(line);
            }
        }
    });
}
