use crate::core::engine::{
    base_url, find_llama_server, terminate_stale_helper, EngineController, EngineStatus,
};
use crate::core::model::{normalize_path, LocalModel};
use crate::core::opencode::{
    clear_undo_state, config_json, install_config, load_undo_state, remove_managed_provider,
    save_undo_state, uninstall_config,
};
use crate::core::scanner::scan_roots;
use crate::core::settings::{AppPaths, AppSettings, GpuOffloadMode};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct SharedAppState {
    pub settings: Mutex<AppSettings>,
    pub models: Mutex<Vec<LocalModel>>,
    pub engine: EngineController,
    pub opencode_feedback: Mutex<Option<(bool, String)>>,
    pub opencode_written: Mutex<bool>,
    detected_llama: Mutex<Option<PathBuf>>,
    revision: AtomicU64,
}

impl SharedAppState {
    pub fn init() -> Arc<Self> {
        // Clean up any stale helper or OpenCode config left behind by a previous hard crash.
        terminate_stale_helper(&AppPaths::engine_record_path());
        Self::cleanup_opencode_static();

        let mut settings = AppSettings::load(&AppPaths::settings_path());
        let roots: Vec<PathBuf> = settings.library_folders.iter().map(PathBuf::from).collect();
        let models = scan_roots(&roots);

        if settings
            .selected_model_id
            .as_ref()
            .is_none_or(|id| !models.iter().any(|m| &m.id == id))
        {
            settings.selected_model_id = models.first().map(|m| m.id.clone());
            let _ = settings.save(&AppPaths::settings_path());
        }

        let detected = find_llama_server(settings.custom_llama_server_path.as_deref());

        Arc::new(Self {
            settings: Mutex::new(settings),
            models: Mutex::new(models),
            engine: EngineController::new(),
            opencode_feedback: Mutex::new(None),
            opencode_written: Mutex::new(false),
            detected_llama: Mutex::new(detected),
            revision: AtomicU64::new(1),
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn bump_revision(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn rescan_models(&self) {
        let roots: Vec<PathBuf> = {
            let s = self.settings.lock().unwrap();
            s.library_folders.iter().map(PathBuf::from).collect()
        };
        // Perform disk I/O without holding any state locks.
        let models = scan_roots(&roots);

        {
            let mut settings = self.settings.lock().unwrap();
            if settings
                .selected_model_id
                .as_ref()
                .is_none_or(|id| !models.iter().any(|m| &m.id == id))
            {
                settings.selected_model_id = models.first().map(|m| m.id.clone());
                let _ = settings.save(&AppPaths::settings_path());
            }
        }
        *self.models.lock().unwrap() = models;
        self.bump_revision();
    }

    pub fn add_library_folder(&self, folder: PathBuf) {
        let normalized = normalize_path(&folder);
        let path_str = normalized.to_string_lossy().into_owned();
        {
            let mut settings = self.settings.lock().unwrap();
            let already_present = settings
                .library_folders
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&path_str));
            if !already_present {
                settings.library_folders.push(path_str);
                settings.library_folders.sort();
                let _ = settings.save(&AppPaths::settings_path());
            }
        }
        self.rescan_models();
    }

    pub fn remove_library_folder(&self, folder: &str) {
        if self.is_folder_locked_by_running_model(folder) {
            return;
        }
        {
            let mut settings = self.settings.lock().unwrap();
            settings
                .library_folders
                .retain(|f| !f.eq_ignore_ascii_case(folder));
            let _ = settings.save(&AppPaths::settings_path());
        }
        self.rescan_models();
    }

    pub fn is_folder_locked_by_running_model(&self, folder: &str) -> bool {
        let running_id = match self.engine.status() {
            EngineStatus::Loading { model_id, .. } | EngineStatus::Running { model_id, .. } => {
                Some(model_id)
            }
            _ => None,
        };
        let Some(id) = running_id else {
            return false;
        };
        let folder_norm = normalize_path(&PathBuf::from(folder));
        let folder_str = folder_norm.to_string_lossy();
        let models = self.models.lock().unwrap();
        models.iter().any(|m| {
            m.id == id && m.root_path.to_string_lossy().eq_ignore_ascii_case(&folder_str)
        })
    }

    pub fn select_model(&self, model_id: String) {
        let mut settings = self.settings.lock().unwrap();
        settings.selected_model_id = Some(model_id);
        let _ = settings.save(&AppPaths::settings_path());
        self.bump_revision();
    }

    pub fn selected_model(&self) -> Option<LocalModel> {
        let settings = self.settings.lock().unwrap();
        let id = settings.selected_model_id.as_deref()?;
        let models = self.models.lock().unwrap();
        models.iter().find(|m| m.id == id).cloned()
    }

    pub fn model_by_id(&self, id: &str) -> Option<LocalModel> {
        let models = self.models.lock().unwrap();
        models.iter().find(|m| m.id == id).cloned()
    }

    pub fn set_port(&self, port: u16) {
        if port < 1024 {
            return;
        }
        let mut settings = self.settings.lock().unwrap();
        settings.port = port;
        let _ = settings.save(&AppPaths::settings_path());
        self.bump_revision();
    }

    pub fn set_context_size(&self, ctx: usize) {
        let mut settings = self.settings.lock().unwrap();
        settings.context_size = ctx;
        let _ = settings.save(&AppPaths::settings_path());
        self.bump_revision();
    }

    pub fn set_gpu_offload(&self, mode: GpuOffloadMode) {
        let mut settings = self.settings.lock().unwrap();
        settings.gpu_offload = mode;
        let _ = settings.save(&AppPaths::settings_path());
        self.bump_revision();
    }

    pub fn set_custom_llama_path(&self, path: Option<String>) {
        let detected = find_llama_server(path.as_deref());
        {
            let mut settings = self.settings.lock().unwrap();
            settings.custom_llama_server_path = path;
            let _ = settings.save(&AppPaths::settings_path());
        }
        *self.detected_llama.lock().unwrap() = detected;
        self.bump_revision();
    }

    pub fn detected_llama_server(&self) -> Option<PathBuf> {
        self.detected_llama.lock().unwrap().clone()
    }

    pub fn toggle_engine(&self) {
        match self.engine.status() {
            EngineStatus::Running { .. } | EngineStatus::Loading { .. } => {
                self.stop_engine();
            }
            EngineStatus::Stopped | EngineStatus::Error(_) => {
                self.start_selected_model();
            }
        }
    }

    pub fn start_selected_model(&self) {
        let Some(model) = self.selected_model() else {
            return;
        };
        let (port, ctx, offload, custom_path) = {
            let s = self.settings.lock().unwrap();
            (
                s.port,
                s.context_size,
                s.gpu_offload,
                s.custom_llama_server_path.clone(),
            )
        };
        *self.opencode_feedback.lock().unwrap() = None;
        self.engine.start(model, port, ctx, offload, custom_path);
        self.bump_revision();
    }

    pub fn stop_engine(&self) {
        self.engine.stop();
        self.cleanup_opencode();
        self.bump_revision();
    }

    pub fn opencode_json_snippet(&self) -> String {
        let (port, ctx) = match self.engine.status() {
            EngineStatus::Running {
                port, context_size, ..
            } => (port, context_size),
            _ => {
                let s = self.settings.lock().unwrap();
                (s.port, s.context_size)
            }
        };
        let name = self
            .active_or_selected_model()
            .map(|m| m.display_name())
            .unwrap_or_else(|| "Local Model Launcher".to_string());
        config_json(port, ctx, &name)
    }

    fn active_or_selected_model(&self) -> Option<LocalModel> {
        if let EngineStatus::Running { model_id, .. } = self.engine.status() {
            if let Some(m) = self.model_by_id(&model_id) {
                return Some(m);
            }
        }
        self.selected_model()
    }

    pub fn active_base_url(&self) -> String {
        let port = match self.engine.status() {
            EngineStatus::Running { port, .. } | EngineStatus::Loading { port, .. } => port,
            _ => self.settings.lock().unwrap().port,
        };
        base_url(port)
    }

    pub fn write_to_opencode_config(&self) {
        let EngineStatus::Running {
            model_id,
            port,
            context_size,
        } = self.engine.status()
        else {
            *self.opencode_feedback.lock().unwrap() = Some((
                false,
                "Start a model first before writing to OpenCode config.".into(),
            ));
            self.bump_revision();
            return;
        };

        let model_name = self
            .model_by_id(&model_id)
            .or_else(|| self.selected_model())
            .map(|m| m.display_name())
            .unwrap_or_else(|| "Local Model Launcher".to_string());

        let already_written = *self.opencode_written.lock().unwrap();
        match install_config(
            port,
            context_size,
            &model_name,
            None,
            !already_written,
            !already_written,
        ) {
            Ok(result) => {
                if !already_written {
                    save_undo_state(
                        &result.to_undo_state(),
                        &AppPaths::opencode_integration_path(),
                    );
                    *self.opencode_written.lock().unwrap() = true;
                }
                let filename = result
                    .file_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                *self.opencode_feedback.lock().unwrap() =
                    Some((true, format!("Written to ~/.config/opencode/{filename}")));
            }
            Err(err) => {
                *self.opencode_feedback.lock().unwrap() = Some((false, err));
            }
        }
        self.bump_revision();
    }

    pub fn cleanup_opencode(&self) {
        Self::cleanup_opencode_static();
        *self.opencode_written.lock().unwrap() = false;
        *self.opencode_feedback.lock().unwrap() = None;
    }

    fn cleanup_opencode_static() {
        let state_path = AppPaths::opencode_integration_path();
        if let Some(undo) = load_undo_state(&state_path) {
            let _ = uninstall_config(&undo);
            clear_undo_state(&state_path);
        } else {
            let _ = remove_managed_provider(None);
        }
    }

    pub fn reconcile_opencode_with_engine(&self) {
        let written = *self.opencode_written.lock().unwrap();
        if written && !matches!(self.engine.status(), EngineStatus::Running { .. }) {
            self.cleanup_opencode();
            self.bump_revision();
        }
    }
}
