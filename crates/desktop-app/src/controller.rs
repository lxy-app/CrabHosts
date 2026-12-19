//! UI-independent desktop state machine and safety transactions.
//!
//! Every method that can change a Profile, activation set, preference, or the
//! system hosts file returns a user-ready error string on failure and leaves the
//! durable state unchanged unless explicitly documented otherwise.

use crabhosts_core::{
    ActivationState, ApplyReport, Document, HostEntry, Profile, Storage, SystemPlan, plan_profiles,
};
use crabhosts_system_client::SystemClient;

use crate::helper::{self, HelperAction, HelperState, HelperStatus};
use crate::login_item::{self, LoginItemStatus};
use crate::preferences::DesktopPreferences;
use crate::search::{SearchEntryView, match_entry_query};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileView {
    pub id: String,
    pub name: String,
    pub entry_count: usize,
    pub enabled_count: usize,
    pub active: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryView {
    pub id: String,
    pub address: String,
    pub hostnames: String,
    pub comment: String,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct PlanPreview {
    pub plan: Option<SystemPlan>,
    pub message: String,
    pub conflict_notice: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ApplyConfirmation {
    pub plan_id: String,
    pub profile_names: Vec<String>,
    pub enabled_count: usize,
}

#[derive(Clone, Debug)]
pub struct ApplyRequest {
    pub preview: PlanPreview,
    pub confirmation: Option<ApplyConfirmation>,
}

pub enum ApplyAuthorization {
    Ready(AuthorizedApply),
    NoConfirmation,
    Busy,
    HelperNotReady {
        message: String,
    },
    StateChanged {
        preview: PlanPreview,
        message: String,
    },
    Failed {
        message: String,
    },
}

/// A plan that passed confirmation and fresh-state checks. Executing it cannot
/// be done without going through [`DesktopController::begin_apply`].
pub struct AuthorizedApply {
    storage: Storage,
    plan: SystemPlan,
}

impl AuthorizedApply {
    pub fn plan(&self) -> &SystemPlan {
        &self.plan
    }

    pub fn execute(self) -> crabhosts_core::Result<ApplyReport> {
        SystemClient::new().apply_plan(&self.storage, &self.plan)
    }
}

#[derive(Clone, Debug)]
pub struct EntryEdit {
    pub profile_name: String,
    pub original: HostEntry,
}

#[derive(Clone, Debug)]
pub struct CreateProfileReport {
    pub name: String,
    pub imported: usize,
}

#[derive(Clone, Debug)]
pub struct DeleteProfileReport {
    pub name: String,
    pub activation_warning: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ImportReport {
    pub profile_name: String,
    pub merged: usize,
}

#[derive(Clone, Debug)]
pub enum PreferenceOutcome {
    ConfirmationRequired { from: usize, to: usize },
    Applied { message: String },
    Rejected { message: String },
}

#[derive(Clone, Debug)]
struct PendingPreferenceChange {
    previous: DesktopPreferences,
    candidate: DesktopPreferences,
}

pub struct DesktopController {
    storage: Storage,
    document: Document,
    selected: Option<String>,
    preferences: DesktopPreferences,
    preference_load_error: Option<String>,
    pending_preference_change: Option<PendingPreferenceChange>,
    activation: ActivationState,
    activation_load_error: Option<String>,
    login_item_status: LoginItemStatus,
    confirmed_plan: Option<SystemPlan>,
    helper_status: HelperStatus,
    helper_busy: bool,
}

impl DesktopController {
    pub fn new(storage: Storage) -> Self {
        let direct = uses_direct_storage(&storage);
        let helper_status = helper::initial_status(&storage);
        let (mut preferences, preference_load_error) =
            match DesktopPreferences::load(storage.paths()) {
                Ok(preferences) => (preferences, None),
                Err(error) => (DesktopPreferences::default(), Some(error.to_string())),
            };

        let login_item_status = if direct {
            if preferences.launch_at_login {
                LoginItemStatus::Enabled
            } else {
                LoginItemStatus::NotInstalled
            }
        } else {
            match login_item::status() {
                Ok(status) => {
                    preferences.launch_at_login = status.is_enabled();
                    status
                }
                Err(_) => LoginItemStatus::Unavailable,
            }
        };

        Self {
            storage,
            document: Document::default(),
            selected: None,
            preferences,
            preference_load_error,
            pending_preference_change: None,
            activation: ActivationState::default(),
            activation_load_error: None,
            login_item_status,
            confirmed_plan: None,
            helper_status,
            helper_busy: false,
        }
    }

    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn preferences(&self) -> &DesktopPreferences {
        &self.preferences
    }

    pub fn preference_load_error(&self) -> Option<&str> {
        self.preference_load_error.as_deref()
    }

    pub fn preference_warning(&self) -> Option<String> {
        self.preference_load_error.as_ref().map(|error| {
            format!(
                "偏好加载失败，已使用默认值且禁止普通修改覆盖原文件；显式恢复默认可修复：{error}"
            )
        })
    }

    pub fn pending_backup_retention_change(&self) -> Option<(usize, usize)> {
        self.pending_preference_change.as_ref().map(|pending| {
            (
                pending.previous.backup_retention,
                pending.candidate.backup_retention,
            )
        })
    }

    pub fn activation(&self) -> &ActivationState {
        &self.activation
    }

    pub fn activation_load_error(&self) -> Option<&str> {
        self.activation_load_error.as_deref()
    }

    pub fn login_item_status(&self) -> LoginItemStatus {
        self.login_item_status
    }

    pub fn uses_direct_storage(&self) -> bool {
        helper::uses_direct_storage(&self.storage)
    }

    pub fn helper_busy(&self) -> bool {
        self.helper_busy
    }

    pub fn helper_status(&self) -> &HelperStatus {
        &self.helper_status
    }

    pub fn helper_state(&self) -> HelperState {
        self.helper_status.state
    }

    /// Replaces the presentation state after a worker-thread probe finished.
    pub fn set_helper_status(&mut self, status: HelperStatus) {
        self.helper_status = status;
    }

    /// An apply needs a ready Helper, an intact activation file and no
    /// in-flight Helper operation.
    pub fn apply_allowed(&self) -> bool {
        self.activation_load_error.is_none()
            && !self.helper_busy
            && self.helper_status.state.allows_apply()
    }

    /// Explains why an apply cannot start right now, for the confirmation
    /// layer and for shells that disable their apply action.
    pub fn apply_block_message(&self) -> Option<String> {
        if self.helper_busy {
            return Some("Helper 正在处理，请稍候。".into());
        }
        if self.helper_status.state.allows_apply() {
            return None;
        }
        if self.helper_status.state == HelperState::Unsupported {
            return Some("当前平台不支持此写入方式。".into());
        }
        Some("请先从侧栏安装或更新系统写入 Helper，再重新预览并确认应用。".into())
    }

    /// Starts an explicit install/update or recheck action. Only actionable
    /// states get an action, and a second action cannot start while busy.
    /// The caller runs the blocking operation on a worker and finishes with
    /// [`DesktopController::finish_helper_action`].
    pub fn begin_helper_action(&mut self) -> Option<HelperAction> {
        if self.helper_busy || !self.helper_status.state.is_actionable() {
            return None;
        }
        self.helper_busy = true;
        Some(if self.helper_status.state.rechecks_only() {
            HelperAction::Recheck
        } else {
            HelperAction::Register
        })
    }

    pub fn finish_helper_action(&mut self, status: HelperStatus) {
        self.helper_status = status;
        self.helper_busy = false;
    }

    pub fn can_quit(&self) -> bool {
        !self.helper_busy
    }

    /// Used by the shell while it performs an OS helper operation that is not
    /// itself a system hosts apply (for example registration or a status probe).
    pub fn set_helper_busy(&mut self, busy: bool) {
        self.helper_busy = busy;
    }

    pub fn profile_views(&self) -> Vec<ProfileView> {
        self.document
            .profiles
            .iter()
            .map(|profile| ProfileView {
                id: profile.id.clone(),
                name: profile.name.clone(),
                entry_count: profile.entries.len(),
                enabled_count: profile.entries.iter().filter(|entry| entry.enabled).count(),
                active: self.activation.is_active(&profile.id),
                selected: self.selected.as_deref() == Some(profile.name.as_str()),
            })
            .collect()
    }

    pub fn selected_profile(&self) -> Option<&Profile> {
        self.selected
            .as_deref()
            .and_then(|name| self.document.profile(name).ok())
    }

    pub fn entry_views(&self) -> Vec<EntryView> {
        self.selected_profile()
            .map(|profile| {
                profile
                    .entries
                    .iter()
                    .map(|entry| EntryView {
                        id: entry.id.clone(),
                        address: entry.ip.clone(),
                        hostnames: entry.hostnames.join(" "),
                        comment: entry.comment.clone().unwrap_or_default(),
                        enabled: entry.enabled,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Filters the selected Profile while preserving its document order.
    ///
    /// An empty or whitespace-only query is a no-op and returns all entries in
    /// the selected Profile. This differs from [`Self::search_entries`], whose
    /// empty-query result is empty. Matching is read-only and includes disabled
    /// entries; comments are not searched.
    pub fn filtered_entry_views(&self, query: &str) -> Vec<EntryView> {
        if query.trim().is_empty() {
            return self.entry_views();
        }
        self.selected_profile()
            .map(|profile| {
                profile
                    .entries
                    .iter()
                    .filter(|entry| match_entry_query(entry, query).is_some())
                    .map(|entry| EntryView {
                        id: entry.id.clone(),
                        address: entry.ip.clone(),
                        hostnames: entry.hostnames.join(" "),
                        comment: entry.comment.clone().unwrap_or_default(),
                        enabled: entry.enabled,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Searches every Profile without reading or writing system hosts.
    ///
    /// Results are ordered by exact, then prefix, then substring match. Within
    /// one match quality the selected Profile comes first; all remaining ties
    /// retain Profile/entry document order. An empty query returns no results.
    pub fn search_entries(&self, query: &str) -> Vec<SearchEntryView> {
        let mut results = Vec::new();
        let mut document_index = 0;
        for profile in &self.document.profiles {
            let profile_selected = self.selected.as_deref() == Some(profile.name.as_str());
            let profile_active = self.activation.is_active(&profile.id);
            for entry in &profile.entries {
                if let Some(match_kind) = match_entry_query(entry, query) {
                    results.push((
                        match_kind,
                        profile_selected,
                        document_index,
                        SearchEntryView {
                            entry_id: entry.id.clone(),
                            profile_id: profile.id.clone(),
                            profile_name: profile.name.clone(),
                            ip: entry.ip.clone(),
                            hostnames: entry.hostnames.clone(),
                            comment: entry.comment.clone().unwrap_or_default(),
                            entry_enabled: entry.enabled,
                            profile_active,
                            profile_selected,
                            match_kind,
                        },
                    ));
                }
                document_index += 1;
            }
        }
        results.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| right.1.cmp(&left.1))
                .then_with(|| left.2.cmp(&right.2))
        });
        results
            .into_iter()
            .map(|(_, _, _, result)| result)
            .collect()
    }

    pub fn active_profile_names(&self) -> Vec<String> {
        self.activation
            .active_profile_ids
            .iter()
            .filter_map(|id| {
                self.document
                    .profiles
                    .iter()
                    .find(|profile| &profile.id == id)
                    .map(|profile| profile.name.clone())
            })
            .collect()
    }

    /// Whether the active combination already matches the system hosts.
    /// Read-only: unlike `preview_active`, this never clears a pending
    /// confirmation and never replaces the current preview.
    pub fn active_set_in_sync(&self) -> bool {
        if self.activation_load_error.is_some() {
            return false;
        }
        plan_profiles(
            &self.storage,
            &self.document,
            &self.activation.active_profile_ids,
        )
        .is_ok_and(|plan| !plan.changed)
    }

    pub fn selected_enabled_count(&self) -> usize {
        self.selected_profile()
            .map(|profile| profile.entries.iter().filter(|entry| entry.enabled).count())
            .unwrap_or(0)
    }

    /// Reloads Profile and activation state. A corrupt activation file keeps
    /// `activation_load_error` set and blocks previews/applies until repaired.
    pub fn refresh(&mut self) -> Result<(), String> {
        self.confirmed_plan = None;

        let document = match self.storage.load() {
            Ok(document) => document,
            Err(error) => {
                let message = format!("Profile 文档加载失败：{error}");
                self.activation_load_error = Some(message.clone());
                return Err(message);
            }
        };
        let activation = match self.storage.load_activation(&document) {
            Ok(activation) => activation,
            Err(error) => {
                let message = format!("启用状态加载失败，已禁止应用：{error}");
                self.activation_load_error = Some(message.clone());
                return Err(message);
            }
        };

        if self
            .selected
            .as_deref()
            .is_some_and(|selected| document.profile(selected).is_err())
        {
            self.selected = None;
        }
        if self.selected.is_none() {
            self.selected = document
                .profiles
                .first()
                .map(|profile| profile.name.clone());
        }
        self.document = document;
        self.activation = activation;
        self.activation_load_error = None;
        Ok(())
    }

    pub fn select_profile(&mut self, name: &str) -> Result<(), String> {
        if self.document.profile(name).is_err() {
            return Err("Profile 已不存在，请刷新。".into());
        }
        self.selected = Some(name.to_owned());
        Ok(())
    }

    pub fn set_profile_active(&mut self, profile_id: &str, active: bool) -> Result<bool, String> {
        if self.helper_busy {
            return Err("启用状态未修改：请等待系统写入完成。".into());
        }
        if let Some(error) = &self.activation_load_error {
            return Err(format!("启用状态加载失败，禁止覆盖本机状态：{error}"));
        }
        if !self
            .document
            .profiles
            .iter()
            .any(|profile| profile.id == profile_id)
        {
            return Err("启用状态未修改：Profile 已不存在，请刷新后重试。".into());
        }

        match self
            .storage
            .update_activation(&self.document, |activation| {
                activation.set_active(profile_id, active)
            }) {
            Ok((activation, changed)) => {
                self.activation = activation;
                if changed {
                    self.confirmed_plan = None;
                }
                Ok(changed)
            }
            Err(error) => Err(format!("启用状态保存失败：{error}")),
        }
    }

    pub fn create_profile(
        &mut self,
        name: &str,
        import_system_hosts: bool,
    ) -> Result<CreateProfileReport, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("请填写 Profile 名称。".into());
        }
        let mut profile = Profile::new(name).map_err(|error| format!("创建失败：{error}"))?;
        let mut imported = 0;
        if import_system_hosts {
            let content = self
                .storage
                .read_hosts()
                .map_err(|error| format!("读取系统 hosts 失败：{error}"))?;
            profile.entries = crabhosts_core::parse_hosts(&content);
            imported = profile.entries.len();
        }

        let mut candidate = self.document.clone();
        candidate
            .add_profile(profile)
            .map_err(|error| format!("创建失败：{error}"))?;
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;

        self.document = candidate;
        self.selected = Some(name.to_owned());
        self.confirmed_plan = None;
        Ok(CreateProfileReport {
            name: name.to_owned(),
            imported,
        })
    }

    pub fn delete_profile(
        &mut self,
        name: &str,
        confirmation: &str,
    ) -> Result<DeleteProfileReport, String> {
        if name.is_empty() || name != confirmation {
            return Err("删除已取消：必须输入完全一致的 Profile 名称。".into());
        }

        let profile_id = self
            .document
            .profiles
            .iter()
            .find(|profile| profile.name == name)
            .map(|profile| profile.id.clone());
        let activation_document = self.document.clone();
        let mut candidate = self.document.clone();
        candidate
            .remove_profile(name)
            .map_err(|error| format!("删除失败：{error}"))?;
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("删除失败：{error}"))?;

        self.document = candidate;
        if self.selected.as_deref() == Some(name) {
            self.selected = None;
        }

        let mut activation_warning = None;
        if let Some(profile_id) = profile_id {
            let cleanup = if let Some(error) = &self.activation_load_error {
                Err(format!("本机启用状态不可用：{error}"))
            } else {
                self.storage
                    .update_activation(&activation_document, |activation| {
                        activation.set_active(&profile_id, false).map(|_| ())
                    })
                    .map(|(activation, _)| activation)
                    .map_err(|error| error.to_string())
            };
            match cleanup {
                Ok(activation) => self.activation = activation,
                Err(error) => {
                    let message = format!("Profile {name:?} 已删除，但启用状态清理失败：{error}");
                    self.activation_load_error = Some(message.clone());
                    activation_warning = Some(message);
                }
            }
        }
        self.confirmed_plan = None;

        Ok(DeleteProfileReport {
            name: name.to_owned(),
            activation_warning,
        })
    }

    pub fn add_entry(
        &mut self,
        ip: &str,
        hostnames: &str,
        comment: &str,
    ) -> Result<String, String> {
        let name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        let entry =
            draft_entry(ip, hostnames, comment).map_err(|error| format!("添加失败：{error}"))?;

        let mut candidate = self.document.clone();
        let profile = candidate
            .profile_mut(&name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?;
        profile
            .add_or_merge_entry(entry)
            .map_err(|error| format!("添加失败：{error}"))?;
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;

        self.document = candidate;
        self.confirmed_plan = None;
        Ok(name)
    }

    pub fn begin_edit_entry(&self, entry_id: &str) -> Result<EntryEdit, String> {
        let profile_name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        let original = self
            .document
            .profile(&profile_name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?
            .entries
            .iter()
            .find(|entry| entry.id == entry_id)
            .cloned()
            .ok_or_else(|| "记录已不存在，请刷新。".to_owned())?;
        Ok(EntryEdit {
            profile_name,
            original,
        })
    }

    pub fn commit_edit_entry(
        &mut self,
        edit: &EntryEdit,
        ip: &str,
        hostnames: &str,
        comment: &str,
    ) -> Result<(), String> {
        if self.selected.as_deref() != Some(edit.profile_name.as_str()) {
            return Err("编辑对象已变化，请取消并重新打开。".into());
        }

        let current = self
            .document
            .profile(&edit.profile_name)
            .map_err(|_| "编辑对象已变化，请取消并重新打开。".to_owned())?
            .entries
            .iter()
            .find(|entry| entry.id == edit.original.id)
            .ok_or_else(|| "编辑对象已变化，请取消并重新打开。".to_owned())?;
        if current.ip != edit.original.ip
            || current.hostnames != edit.original.hostnames
            || current.comment != edit.original.comment
            || current.enabled != edit.original.enabled
        {
            return Err("编辑对象已变化，请取消并重新打开。".into());
        }

        let mut updated =
            draft_entry(ip, hostnames, comment).map_err(|error| format!("保存失败：{error}"))?;
        updated.id = edit.original.id.clone();
        updated.enabled = edit.original.enabled;

        let mut latest = self
            .storage
            .load()
            .map_err(|error| format!("保存失败：{error}"))?;
        let entry = latest
            .profile_mut(&edit.profile_name)
            .map_err(|error| format!("保存失败：{error}"))?
            .entries
            .iter_mut()
            .find(|entry| entry.id == edit.original.id)
            .ok_or_else(|| format!("保存失败：{}", crabhosts_core::Error::Conflict))?;
        if entry.ip != edit.original.ip
            || entry.hostnames != edit.original.hostnames
            || entry.comment != edit.original.comment
            || entry.enabled != edit.original.enabled
        {
            return Err(format!("保存失败：{}", crabhosts_core::Error::Conflict));
        }
        *entry = updated;
        self.storage
            .save(&mut latest)
            .map_err(|error| format!("保存失败：{error}"))?;

        self.document = latest;
        self.confirmed_plan = None;
        Ok(())
    }

    pub fn toggle_entry(&mut self, index: usize) -> Result<bool, String> {
        let name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        let mut candidate = self.document.clone();
        let profile = candidate
            .profile_mut(&name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?;
        let entry = profile
            .entries
            .get_mut(index)
            .ok_or_else(|| "记录已不存在，请刷新。".to_owned())?;
        entry.enabled = !entry.enabled;
        let enabled = entry.enabled;
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;
        self.document = candidate;
        self.confirmed_plan = None;
        Ok(enabled)
    }

    pub fn set_entry_enabled(&mut self, entry_id: &str, enabled: bool) -> Result<bool, String> {
        let name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        let mut candidate = self.document.clone();
        let profile = candidate
            .profile_mut(&name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?;
        let entry = profile
            .entries
            .iter_mut()
            .find(|entry| entry.id == entry_id)
            .ok_or_else(|| "记录已不存在，请刷新。".to_owned())?;
        if entry.enabled == enabled {
            return Ok(false);
        }
        entry.enabled = enabled;
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;
        self.document = candidate;
        self.confirmed_plan = None;
        Ok(true)
    }

    pub fn remove_entries(&mut self, entry_ids: &[String]) -> Result<usize, String> {
        let name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        if entry_ids.is_empty() {
            return Ok(0);
        }

        let mut candidate = self.document.clone();
        let profile = candidate
            .profile_mut(&name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?;
        let before = profile.entries.len();
        profile
            .entries
            .retain(|entry| !entry_ids.iter().any(|id| id == &entry.id));
        let removed = before - profile.entries.len();
        if removed == 0 {
            return Err("记录已不存在，请刷新。".into());
        }
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;
        self.document = candidate;
        self.confirmed_plan = None;
        Ok(removed)
    }

    pub fn import_from_system_hosts(&mut self) -> Result<ImportReport, String> {
        let name = self
            .selected
            .clone()
            .ok_or_else(|| "请先选择一个 Profile。".to_owned())?;
        let content = self
            .storage
            .read_hosts()
            .map_err(|error| format!("读取系统 hosts 失败：{error}"))?;
        let imported = crabhosts_core::parse_hosts(&content);
        if imported.is_empty() {
            return Err("系统 hosts 中没有可导入的记录。".into());
        }

        let mut candidate = self.document.clone();
        let profile = candidate
            .profile_mut(&name)
            .map_err(|_| "Profile 已不存在，请刷新。".to_owned())?;
        let mut merged = 0;
        for entry in imported {
            if profile.add_or_merge_entry(entry).is_ok() {
                merged += 1;
            }
        }
        self.storage
            .save(&mut candidate)
            .map_err(|error| format!("保存失败：{error}"))?;
        self.document = candidate;
        self.confirmed_plan = None;
        Ok(ImportReport {
            profile_name: name,
            merged,
        })
    }

    pub fn preview_active(&mut self) -> PlanPreview {
        self.confirmed_plan = None;
        if let Some(error) = &self.activation_load_error {
            return PlanPreview {
                plan: None,
                message: format!("启用状态加载失败，已禁止预览和应用：{error}"),
                conflict_notice: None,
            };
        }

        match plan_profiles(
            &self.storage,
            &self.document,
            &self.activation.active_profile_ids,
        ) {
            Ok(plan) => self.preview_from_plan(plan),
            Err(error) => self.preview_from_error(error),
        }
    }

    pub fn request_apply(&mut self) -> ApplyRequest {
        let preview = self.preview_active();
        let confirmation = preview
            .plan
            .as_ref()
            .filter(|plan| plan.changed)
            .map(|plan| ApplyConfirmation {
                plan_id: plan.plan_id.clone(),
                profile_names: plan.profile_names.clone(),
                enabled_count: plan
                    .profile_ids
                    .iter()
                    .filter_map(|id| {
                        self.document
                            .profiles
                            .iter()
                            .find(|profile| &profile.id == id)
                            .map(|profile| {
                                profile.entries.iter().filter(|entry| entry.enabled).count()
                            })
                    })
                    .sum(),
            });
        if confirmation.is_some() {
            self.confirmed_plan = preview.plan.clone();
        }
        ApplyRequest {
            preview,
            confirmation,
        }
    }

    pub fn cancel_apply_confirmation(&mut self) {
        self.confirmed_plan = None;
    }

    /// Re-reads Profile, activation, and hosts, checks the approved plan ID,
    /// and marks the controller busy for the actual write. A stale approval is
    /// revoked and returned for a fresh confirmation.
    pub fn begin_apply(&mut self) -> ApplyAuthorization {
        if self.helper_busy {
            return ApplyAuthorization::Busy;
        }
        if let Some(message) = self.apply_block_message() {
            // A refused attempt invalidates any earlier confirmation: the
            // user must preview and confirm again once the Helper is ready.
            self.confirmed_plan = None;
            return ApplyAuthorization::HelperNotReady { message };
        }
        let Some(approved) = self.confirmed_plan.take() else {
            return ApplyAuthorization::NoConfirmation;
        };

        let latest = self.storage.load().and_then(|document| {
            self.storage
                .load_activation(&document)
                .map(|activation| (document, activation))
        });
        let (latest_document, latest_activation) = match latest {
            Ok(latest) => latest,
            Err(error) => {
                let message = format!("Profile 或启用状态加载失败，已取消本次应用：{error}");
                self.activation_load_error = Some(message.clone());
                return ApplyAuthorization::Failed { message };
            }
        };

        self.document = latest_document;
        self.activation = latest_activation;
        self.activation_load_error = None;
        if self
            .selected
            .as_deref()
            .is_some_and(|selected| self.document.profile(selected).is_err())
        {
            self.selected = self
                .document
                .profiles
                .first()
                .map(|profile| profile.name.clone());
        }

        let fresh = match plan_profiles(
            &self.storage,
            &self.document,
            &self.activation.active_profile_ids,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                return ApplyAuthorization::Failed {
                    message: format!("生成应用计划失败：{error}"),
                };
            }
        };

        if fresh.plan_id == approved.plan_id {
            self.helper_busy = true;
            ApplyAuthorization::Ready(AuthorizedApply {
                storage: self.storage.clone(),
                plan: approved,
            })
        } else {
            let preview = self.preview_from_plan(fresh);
            ApplyAuthorization::StateChanged {
                preview,
                message: "系统 hosts、Profile 或启用组合在预览后已变化，已取消本次应用；请重新预览并确认。"
                    .into(),
            }
        }
    }

    /// Clears the busy flag, reloads desktop state from disk, and prunes old
    /// backups only after a successful changed apply. Never retries.
    pub fn finish_apply(&mut self, result: crabhosts_core::Result<ApplyReport>) -> String {
        self.helper_busy = false;
        let refresh_error = self.refresh().err();

        match result {
            Ok(report) if report.changed => {
                let prune = self
                    .storage
                    .backups()
                    .prune(self.preferences.backup_retention);
                let action = if report.operation == "apply_profiles" {
                    if report.profile_names.is_empty() {
                        "已移除 CrabHosts 托管区块".to_owned()
                    } else {
                        format!("已应用启用组合（{}）", report.profile_names.join("、"))
                    }
                } else {
                    format!("已应用 {:?}", report.source)
                };
                let mut message = format!(
                    "{action}。备份 ID：{}",
                    report.backup_id.as_deref().unwrap_or("无")
                );
                match prune {
                    Ok(0) => {}
                    Ok(count) => message.push_str(&format!("；已清理 {count} 份最旧备份")),
                    Err(error) => {
                        message.push_str(&format!("；系统 hosts 已更新，但旧备份清理失败：{error}"))
                    }
                }
                if let Some(error) = refresh_error {
                    message.push_str(&format!("；应用后桌面状态刷新失败：{error}"));
                }
                message
            }
            Ok(_) => {
                let mut message = "没有需要应用的变更。".to_owned();
                if let Some(error) = refresh_error {
                    message.push_str(&format!("；应用后桌面状态刷新失败：{error}"));
                }
                message
            }
            Err(error) => {
                format!("应用失败：{error}。请刷新确认系统 hosts 状态，不要自动重试。")
            }
        }
    }

    pub fn change_preference(&mut self, key: &str, value: &str) -> PreferenceOutcome {
        if self.pending_preference_change.is_some() {
            return PreferenceOutcome::Rejected {
                message: "偏好未保存：请先确认或取消待处理的备份保留调整。".into(),
            };
        }
        let previous = self.preferences.clone();
        let mut candidate = previous.clone();
        if let Err(error) = candidate.apply(key, value) {
            return PreferenceOutcome::Rejected {
                message: format!("偏好未保存：{error}"),
            };
        }

        if key == "backup-retention"
            && candidate.backup_retention < previous.backup_retention
            && self.preference_load_error.is_none()
        {
            let from = previous.backup_retention;
            let to = candidate.backup_retention;
            self.pending_preference_change = Some(PendingPreferenceChange {
                previous,
                candidate,
            });
            return PreferenceOutcome::ConfirmationRequired { from, to };
        }

        self.commit_preferences(previous, candidate, false)
    }

    pub fn confirm_backup_retention_change(&mut self) -> PreferenceOutcome {
        let Some(pending) = self.pending_preference_change.take() else {
            return PreferenceOutcome::Rejected {
                message: "没有待确认的备份保留调整。".into(),
            };
        };
        if self.preferences != pending.previous {
            return PreferenceOutcome::Rejected {
                message: "偏好已变化，本次备份保留调整已取消；请重新操作。".into(),
            };
        }
        self.commit_preferences(pending.previous, pending.candidate, false)
    }

    pub fn cancel_backup_retention_change(&mut self) {
        self.pending_preference_change = None;
    }

    pub fn reset_preferences(&mut self) -> PreferenceOutcome {
        self.pending_preference_change = None;
        let previous = self.preferences.clone();
        self.commit_preferences(previous, DesktopPreferences::default(), true)
    }

    fn commit_preferences(
        &mut self,
        previous: DesktopPreferences,
        candidate: DesktopPreferences,
        explicit_reset: bool,
    ) -> PreferenceOutcome {
        if !explicit_reset && self.preference_load_error.is_some() {
            return PreferenceOutcome::Rejected {
                message: "偏好未保存：原偏好文件加载失败，普通修改不会覆盖它；请显式选择“恢复默认偏好设置”进行修复。".into(),
            };
        }

        let direct = uses_direct_storage(&self.storage);
        let login_changed = previous.launch_at_login != candidate.launch_at_login;
        if login_changed
            && !direct
            && let Err(error) = login_item::set_enabled(candidate.launch_at_login)
        {
            return PreferenceOutcome::Rejected {
                message: format!("登录启动设置失败：{error}"),
            };
        }

        let paths = self.storage.paths().clone();
        if let Err(error) = candidate.save(&paths) {
            let rollback = if login_changed && !direct {
                login_item::set_enabled(previous.launch_at_login).err()
            } else {
                None
            };
            let rollback_failed = rollback.is_some();
            let mut message = match rollback {
                Some(rollback) => format!(
                    "偏好保存失败：{error}；登录启动回滚也失败：{rollback}。请检查系统状态。"
                ),
                None => format!("偏好保存失败，已保持原设置：{error}"),
            };
            self.sync_login_item_status();
            if rollback_failed {
                if self.login_item_status != LoginItemStatus::Unavailable {
                    self.preferences.launch_at_login = self.login_item_status.is_enabled();
                    message.push_str("；开关已按实际系统状态校准");
                } else {
                    message.push_str("；当前无法确认登录项实际状态");
                }
            }
            return PreferenceOutcome::Rejected { message };
        }

        self.preferences = candidate;
        self.preference_load_error = None;
        self.sync_login_item_status();
        let message = if self.login_item_status == LoginItemStatus::RequiresApproval {
            "偏好已保存；登录启动仍需在 macOS 系统设置中批准。"
        } else {
            "偏好已保存到此设备。"
        };
        PreferenceOutcome::Applied {
            message: message.into(),
        }
    }

    fn sync_login_item_status(&mut self) {
        self.login_item_status = if uses_direct_storage(&self.storage) {
            if self.preferences.launch_at_login {
                LoginItemStatus::Enabled
            } else {
                LoginItemStatus::NotInstalled
            }
        } else {
            login_item::status().unwrap_or(LoginItemStatus::Unavailable)
        };
    }

    fn preview_from_plan(&self, plan: SystemPlan) -> PlanPreview {
        let names = if plan.profile_names.is_empty() {
            "无".to_owned()
        } else {
            plan.profile_names.join("、")
        };
        let message = if plan.changed {
            format!("当前启用组合（{names}）有待应用变更，尚未修改系统 hosts。")
        } else {
            format!("系统 hosts 已与当前启用组合（{names}）一致。")
        };
        PlanPreview {
            plan: Some(plan),
            message,
            conflict_notice: None,
        }
    }

    fn preview_from_error(&self, error: crabhosts_core::Error) -> PlanPreview {
        let conflict_notice = match &error {
            crabhosts_core::Error::ProfileConflicts(conflicts) => Some(format!(
                "启用组合有主机名冲突（{} 处）；请查看差异预览并停用冲突记录。",
                conflicts.len()
            )),
            _ => None,
        };
        PlanPreview {
            plan: None,
            message: format!("预览失败：{error}"),
            conflict_notice,
        }
    }
}

pub fn draft_entry(ip: &str, hostnames: &str, comment: &str) -> crabhosts_core::Result<HostEntry> {
    let hostnames = hostnames.split_whitespace().map(str::to_owned).collect();
    let comment = comment.trim();
    HostEntry::new(
        ip.trim(),
        hostnames,
        true,
        (!comment.is_empty()).then(|| comment.to_owned()),
    )
}

fn uses_direct_storage(storage: &Storage) -> bool {
    helper::uses_direct_storage(storage)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crabhosts_core::{AppPaths, HostEntry, Profile};

    use super::*;
    use crate::preferences::DesktopPreferences;

    fn profile(name: &str, ip: &str, hostname: &str) -> Profile {
        let mut profile = Profile::new(name).unwrap();
        profile
            .add_or_merge_entry(
                HostEntry::new(ip, vec![hostname.to_owned()], true, Some("测试".into())).unwrap(),
            )
            .unwrap();
        profile
    }

    fn fixture(hosts: &str, profiles: Vec<Profile>) -> (tempfile::TempDir, Storage) {
        let directory = tempfile::tempdir().unwrap();
        let hosts_path = directory.path().join("hosts");
        fs::write(&hosts_path, hosts).unwrap();
        let storage = Storage::new(AppPaths::new(directory.path().join("config"), hosts_path));
        if !profiles.is_empty() {
            let mut document = Document::default();
            for profile in profiles {
                document.add_profile(profile).unwrap();
            }
            storage.save(&mut document).unwrap();
        }
        (directory, storage)
    }

    fn controller(storage: Storage) -> DesktopController {
        let mut controller = DesktopController::new(storage);
        controller.refresh().unwrap();
        controller
    }

    #[test]
    fn profile_and_entry_edits_are_device_local_and_persist() {
        let original_hosts = "127.0.0.1 localhost\n10.0.0.9 imported.local\n";
        let (_directory, storage) = fixture(original_hosts, Vec::new());
        let mut app = controller(storage.clone());

        let created = app.create_profile("dev", true).unwrap();
        assert_eq!(created.name, "dev");
        assert_eq!(created.imported, 2);
        let profile = app.profile_views().remove(0);
        assert!(profile.selected);
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            original_hosts
        );

        app.select_profile("dev").unwrap();
        app.add_entry("10.0.0.2", "api.local web.local", "local")
            .unwrap();
        let entry = app.entry_views().remove(0);
        let edit = app.begin_edit_entry(&entry.id).unwrap();
        app.commit_edit_entry(&edit, "10.0.0.3", "renamed.local", "已修改")
            .unwrap();
        assert_eq!(app.entry_views()[0].address, "10.0.0.3");
        assert_eq!(app.entry_views()[0].hostnames, "renamed.local");

        app.remove_entries(&[entry.id]).unwrap();
        assert_eq!(app.entry_views().len(), 2);
        assert!(app.set_profile_active(&profile.id, true).unwrap());
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            original_hosts
        );

        let reloaded = controller(storage);
        assert_eq!(reloaded.selected(), Some("dev"));
        assert_eq!(reloaded.entry_views().len(), 2);
        assert!(reloaded.activation().is_active(&profile.id));
    }

    #[test]
    fn activation_changes_are_local_and_clear_an_existing_confirmation() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(
            hosts,
            vec![
                profile("dev", "10.0.0.2", "api.local"),
                profile("work", "10.0.0.3", "work.local"),
            ],
        );
        let mut app = controller(storage.clone());
        let dev_id = app.profile_views()[0].id.clone();
        let work_id = app.profile_views()[1].id.clone();
        let document_before = app.document().revision;

        assert!(app.set_profile_active(&dev_id, true).unwrap());
        let request = app.request_apply();
        assert!(request.confirmation.is_some());
        assert!(app.set_profile_active(&work_id, true).unwrap());
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::NoConfirmation
        ));
        assert_eq!(app.document().revision, document_before);
        assert_eq!(app.document().profiles.len(), 2);
        assert_eq!(app.activation().active_profile_ids, vec![dev_id, work_id]);
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
    }

    #[test]
    fn stale_plan_and_busy_state_block_authorization() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();

        let request = app.request_apply();
        let confirmation = request.confirmation.unwrap();
        assert_eq!(confirmation.profile_names, vec!["dev"]);
        let changed_hosts = format!("{hosts}192.0.2.1 external.local\n");
        fs::write(storage.paths().hosts_file.clone(), &changed_hosts).unwrap();
        match app.begin_apply() {
            ApplyAuthorization::StateChanged { preview, message } => {
                assert!(preview.plan.is_some());
                assert_ne!(preview.plan.unwrap().plan_id, confirmation.plan_id);
                assert!(message.contains("已变化"));
            }
            _ => panic!("stale plan must require a fresh confirmation"),
        }
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            changed_hosts
        );

        app.request_apply();
        app.set_helper_busy(true);
        assert!(matches!(app.begin_apply(), ApplyAuthorization::Busy));
        app.set_helper_busy(false);
        assert!(matches!(app.begin_apply(), ApplyAuthorization::Ready(_)));
        assert!(app.helper_busy());
        app.finish_apply(Ok(ApplyReport {
            operation: "apply_profiles".into(),
            source: "none".into(),
            profile_ids: Vec::new(),
            profile_names: Vec::new(),
            changed: false,
            backup_id: None,
            hosts_sha256: String::new(),
        }));
        assert!(!app.helper_busy());
    }

    #[test]
    fn helper_state_gates_apply_and_recheck_never_reinstalls() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();
        assert!(app.helper_state().allows_apply());

        app.set_helper_status(HelperStatus::new(HelperState::NotInstalled, "未安装"));
        assert!(!app.apply_allowed());
        assert!(app.apply_block_message().unwrap().contains("安装或更新"));
        let request = app.request_apply();
        assert!(request.confirmation.is_some());
        let authorization = app.begin_apply();
        let ApplyAuthorization::HelperNotReady { message } = authorization else {
            panic!("an apply without a ready Helper must be refused");
        };
        assert!(message.contains("安装或更新"));
        assert!(!app.helper_busy());
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
        // The refused attempt revoked the earlier confirmation.
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::HelperNotReady { .. }
        ));

        assert_eq!(app.begin_helper_action(), Some(HelperAction::Register));
        assert!(app.helper_busy());
        assert!(app.begin_helper_action().is_none());
        assert!(matches!(app.begin_apply(), ApplyAuthorization::Busy));
        app.finish_helper_action(HelperStatus::new(
            HelperState::RequiresApproval,
            "等待系统批准",
        ));
        assert!(!app.helper_busy());
        assert_eq!(app.begin_helper_action(), Some(HelperAction::Recheck));
        app.finish_helper_action(HelperStatus::new(HelperState::Ready, "已就绪"));
        assert!(app.apply_allowed());
        assert!(app.apply_block_message().is_none());

        // Confirmation was revoked above, so a fresh preview is required.
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::NoConfirmation
        ));
        assert!(app.request_apply().confirmation.is_some());
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::Ready(AuthorizedApply { .. })
        ));
        assert!(app.helper_busy());
        app.finish_apply(Ok(report_without_changes()));
        assert!(!app.helper_busy());
    }

    #[test]
    fn active_set_in_sync_is_a_read_only_probe() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        assert!(app.active_set_in_sync());
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();
        assert!(!app.active_set_in_sync());

        // A pending confirmation must survive the read-only Tray probe.
        assert!(app.request_apply().confirmation.is_some());
        assert!(!app.active_set_in_sync());
        let authorization = app.begin_apply();
        let ApplyAuthorization::Ready(apply) = authorization else {
            panic!("the Tray in-sync probe must not revoke the confirmation");
        };
        let report = apply.execute().unwrap();
        assert!(report.changed);
        let message = app.finish_apply(Ok(report));
        assert!(message.contains("备份 ID"));
        assert!(app.active_set_in_sync());
        let written = fs::read_to_string(storage.paths().hosts_file.clone()).unwrap();
        assert!(written.contains("10.0.0.2\tapi.local"));
        assert!(written.contains("# >>> CrabHosts managed"));
    }

    #[test]
    fn delete_profile_requires_exact_name_and_clears_activation() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(
            hosts,
            vec![
                profile("dev", "10.0.0.2", "api.local"),
                profile("work", "10.0.0.3", "work.local"),
            ],
        );
        let mut app = controller(storage.clone());
        let dev_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&dev_id, true).unwrap();

        assert!(app.delete_profile("dev", "Dev").is_err());
        assert!(app.delete_profile("dev", "").is_err());
        assert_eq!(app.document().profiles.len(), 2);
        assert!(app.activation().is_active(&dev_id));

        let report = app.delete_profile("dev", "dev").unwrap();
        assert_eq!(report.name, "dev");
        assert!(report.activation_warning.is_none());
        assert_eq!(app.document().profiles.len(), 1);
        assert_eq!(app.document().profiles[0].name, "work");
        assert!(!app.activation().is_active(&dev_id));
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
        assert!(storage.backups().list().unwrap().is_empty());
        assert!(app.delete_profile("dev", "dev").is_err());

        let reloaded = controller(storage);
        assert_eq!(reloaded.document().profiles.len(), 1);
        assert!(!reloaded.activation().is_active(&dev_id));
    }

    #[test]
    fn import_from_system_hosts_merges_only_into_the_selected_profile() {
        let hosts = "127.0.0.1 localhost\n10.0.0.3 imported.local\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let before = app.entry_views().len();

        let report = app.import_from_system_hosts().unwrap();
        assert_eq!(report.profile_name, "dev");
        assert!(report.merged > 0);
        assert!(app.entry_views().len() >= before);
        assert!(
            app.entry_views()
                .iter()
                .any(|entry| entry.hostnames.contains("imported.local"))
        );
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );

        fs::write(storage.paths().hosts_file.clone(), "").unwrap();
        assert!(app.import_from_system_hosts().is_err());
    }

    fn report_without_changes() -> ApplyReport {
        ApplyReport {
            operation: "apply_profiles".into(),
            source: "none".into(),
            profile_ids: Vec::new(),
            profile_names: Vec::new(),
            changed: false,
            backup_id: None,
            hosts_sha256: String::new(),
        }
    }

    #[test]
    fn entry_activation_is_bound_to_its_stable_id() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let entry_id = app.entry_views()[0].id.clone();

        assert!(app.set_entry_enabled(&entry_id, false).unwrap());
        assert!(!app.set_entry_enabled(&entry_id, false).unwrap());
        assert!(!app.entry_views()[0].enabled);
        assert!(app.set_entry_enabled("missing-entry", true).is_err());
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
    }

    #[test]
    fn cancelling_an_apply_confirmation_revokes_authorization() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();

        assert!(app.request_apply().confirmation.is_some());
        app.cancel_apply_confirmation();
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::NoConfirmation
        ));
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
    }

    #[test]
    fn confirmed_apply_writes_only_the_isolated_hosts_file() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let profile_id = app.profile_views()[0].id.clone();
        app.set_profile_active(&profile_id, true).unwrap();

        let request = app.request_apply();
        assert!(request.confirmation.is_some());
        let authorization = app.begin_apply();
        let ApplyAuthorization::Ready(apply) = authorization else {
            panic!("confirmed apply was not authorized");
        };
        let report = apply.execute().unwrap();
        assert!(report.changed);
        assert!(app.helper_busy());
        let message = app.finish_apply(Ok(report));
        assert!(message.contains("备份 ID"));
        let written = fs::read_to_string(storage.paths().hosts_file.clone()).unwrap();
        assert!(written.contains("127.0.0.1 localhost"));
        assert!(written.contains("10.0.0.2\tapi.local"));
        assert_eq!(storage.backups().list().unwrap().len(), 1);
        assert!(!app.helper_busy());
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::NoConfirmation
        ));
    }

    #[test]
    fn corrupt_activation_fails_closed_and_blocks_preview_and_apply() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        fs::write(storage.paths().activation_file.clone(), "{broken").unwrap();

        let mut app = DesktopController::new(storage.clone());
        assert!(app.refresh().is_err());
        assert!(app.activation_load_error().is_some());
        assert!(app.preview_active().plan.is_none());
        assert!(app.request_apply().confirmation.is_none());
        assert!(matches!(
            app.begin_apply(),
            ApplyAuthorization::NoConfirmation
        ));
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
    }

    #[test]
    fn stale_entry_edit_never_overwrites_external_changes() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, vec![profile("dev", "10.0.0.2", "api.local")]);
        let mut app = controller(storage.clone());
        let entry = app.entry_views().remove(0);
        let edit = app.begin_edit_entry(&entry.id).unwrap();

        let mut latest = storage.load().unwrap();
        latest.profile_mut("dev").unwrap().entries[0].ip = "10.0.0.99".into();
        storage.save(&mut latest).unwrap();

        assert!(
            app.commit_edit_entry(&edit, "10.0.0.3", "new.local", "merge")
                .is_err()
        );
        assert_eq!(
            storage.load().unwrap().profile("dev").unwrap().entries[0].ip,
            "10.0.0.99"
        );
        assert_eq!(
            fs::read_to_string(storage.paths().hosts_file.clone()).unwrap(),
            hosts
        );
    }

    #[test]
    fn preferences_require_confirmation_and_fail_closed_when_corrupt() {
        let hosts = "127.0.0.1 localhost\n";
        let (_directory, storage) = fixture(hosts, Vec::new());
        let preferences = DesktopPreferences {
            backup_retention: 50,
            ..DesktopPreferences::default()
        };
        preferences.save(storage.paths()).unwrap();
        let paths = storage.paths().clone();
        let mut app = controller(storage.clone());

        assert!(matches!(
            app.change_preference("backup-retention", "20"),
            PreferenceOutcome::ConfirmationRequired { from: 50, to: 20 }
        ));
        assert_eq!(app.pending_backup_retention_change(), Some((50, 20)));
        assert_eq!(
            DesktopPreferences::load(&paths).unwrap().backup_retention,
            50
        );
        app.cancel_backup_retention_change();
        assert_eq!(app.pending_backup_retention_change(), None);

        app.change_preference("backup-retention", "20");
        assert!(matches!(
            app.confirm_backup_retention_change(),
            PreferenceOutcome::Applied { .. }
        ));
        assert_eq!(app.preferences().backup_retention, 20);
        assert_eq!(
            DesktopPreferences::load(&paths).unwrap().backup_retention,
            20
        );

        fs::write(DesktopPreferences::path(&paths), "{broken").unwrap();
        let mut corrupt = DesktopController::new(storage);
        assert!(corrupt.preference_load_error().is_some());
        assert!(matches!(
            corrupt.change_preference("theme", "dark"),
            PreferenceOutcome::Rejected { .. }
        ));
        assert_eq!(
            fs::read_to_string(DesktopPreferences::path(&paths)).unwrap(),
            "{broken"
        );
        assert!(matches!(
            corrupt.reset_preferences(),
            PreferenceOutcome::Applied { .. }
        ));
        assert_eq!(
            DesktopPreferences::load(&paths).unwrap(),
            DesktopPreferences::default()
        );
    }
}
