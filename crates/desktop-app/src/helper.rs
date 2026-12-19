//! macOS privileged Helper discovery and registration state.
//!
//! The blocking XPC/SMAppService calls live in `crabhosts-system-client`. This
//! module keeps the state classification and the privilege boundary out of
//! the GPUI shell: only the explicit install/update action may call
//! `register_helper`, and a system write is allowed only when the Helper is
//! ready (or when the isolated direct writer is active).

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crabhosts_core::{HELPER_PROTOCOL_VERSION, Storage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperState {
    Checking,
    Ready,
    NotInstalled,
    RequiresApproval,
    RegisteredUnavailable,
    Unavailable,
    Unsupported,
    Direct,
}

impl HelperState {
    /// Only a ready Helper (or the isolated direct writer) may apply hosts.
    pub fn allows_apply(self) -> bool {
        matches!(self, Self::Ready | Self::Direct)
    }

    /// States that get an install/update/recheck entry point in the shell.
    pub fn is_actionable(self) -> bool {
        matches!(
            self,
            Self::NotInstalled
                | Self::RequiresApproval
                | Self::RegisteredUnavailable
                | Self::Unavailable
        )
    }

    /// Rechecking only reads the registration state; it must never call
    /// `register_helper` again while the user is completing or awaiting
    /// approval. Only install/update may request a new system registration.
    pub fn rechecks_only(self) -> bool {
        matches!(self, Self::RequiresApproval | Self::RegisteredUnavailable)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => "正在检查系统写入 Helper…",
            Self::Ready => "系统写入 Helper 已就绪",
            Self::NotInstalled => "系统写入 Helper 未安装",
            Self::RequiresApproval => "Helper 需要安装或更新授权",
            Self::RegisteredUnavailable => "Helper 已注册，等待服务就绪",
            Self::Unavailable => "系统写入 Helper 不可用",
            Self::Unsupported => "当前平台不支持 Helper",
            Self::Direct => "直接写入（测试/演示）",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperStatus {
    pub state: HelperState,
    pub message: String,
}

impl HelperStatus {
    pub fn new(state: HelperState, message: impl Into<String>) -> Self {
        Self {
            state,
            message: message.into(),
        }
    }
}

/// The two operations a shell may run on a worker thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperAction {
    /// Explicit "安装/更新 Helper" after the confirmation dialog.
    Register,
    /// "重新检查" while macOS is waiting for approval or the XPC service.
    Recheck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegistrationState {
    NotRegistered,
    Enabled,
    RequiresApproval,
    NotFound,
    Unsupported,
}

impl RegistrationState {
    fn label(self) -> &'static str {
        match self {
            Self::NotRegistered => "not_registered",
            Self::Enabled => "enabled",
            Self::RequiresApproval => "requires_approval",
            Self::NotFound => "not_found",
            Self::Unsupported => "unsupported",
        }
    }
}

#[cfg(target_os = "macos")]
impl From<crabhosts_system_client::HelperRegistrationStatus> for RegistrationState {
    fn from(value: crabhosts_system_client::HelperRegistrationStatus) -> Self {
        use crabhosts_system_client::HelperRegistrationStatus as Status;
        match value {
            Status::NotRegistered => Self::NotRegistered,
            Status::Enabled => Self::Enabled,
            Status::RequiresApproval => Self::RequiresApproval,
            Status::NotFound => Self::NotFound,
            Status::Unsupported => Self::Unsupported,
        }
    }
}

/// True when writes go straight to a temporary hosts file instead of the
/// signed Helper. This is the only case where administrator privileges are
/// never involved.
pub fn uses_direct_storage(storage: &Storage) -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    std::env::var_os(crabhosts_core::HOSTS_FILE_ENV).is_some()
        || storage.paths().hosts_file != std::path::Path::new("/etc/hosts")
}

/// The state a shell shows before it has completed its first probe.
pub fn initial_status(storage: &Storage) -> HelperStatus {
    if uses_direct_storage(storage) {
        return HelperStatus::new(HelperState::Direct, "隔离测试模式 · 直接写入临时 hosts");
    }

    #[cfg(target_os = "macos")]
    {
        if option_env!("CRABHOSTS_TEAM_ID").is_none() {
            return HelperStatus::new(
                HelperState::Unsupported,
                "正式系统写入需要签名 .app；请使用 macOS 打包脚本",
            );
        }
        HelperStatus::new(HelperState::Checking, "正在检查系统写入 Helper…")
    }

    #[cfg(not(target_os = "macos"))]
    {
        HelperStatus::new(HelperState::Unsupported, "当前平台不需要 macOS Helper")
    }
}

/// Classifies the response of a Helper status probe. Pure so it can be tested
/// without an installed Helper.
fn probe_status(protocol_version: u16, helper_version: &str) -> HelperStatus {
    if protocol_version == HELPER_PROTOCOL_VERSION && helper_version == env!("CARGO_PKG_VERSION") {
        HelperStatus::new(
            HelperState::Ready,
            format!("系统写入 Helper 已就绪 · v{helper_version}"),
        )
    } else {
        HelperStatus::new(
            HelperState::Unavailable,
            "Helper 版本或协议不匹配，请更新 Helper",
        )
    }
}

/// Maps a failed probe onto the state the user can act on. `protocol_error`
/// distinguishes a reachable but incompatible Helper from an unreachable one:
/// a registered Helper that rejects the protocol must offer install/update
/// instead of an endless "recheck".
fn failure_status(
    error: &str,
    protocol_error: bool,
    registration: Option<RegistrationState>,
) -> HelperStatus {
    if protocol_error && registration == Some(RegistrationState::Enabled) {
        return HelperStatus::new(
            HelperState::Unavailable,
            format!("Helper 版本或协议不兼容，请点击“安装/更新”：{error}"),
        );
    }
    let (state, message) = match registration {
        Some(RegistrationState::NotRegistered | RegistrationState::NotFound) => (
            HelperState::NotInstalled,
            "系统写入 Helper 未安装；安装时需管理员批准".to_owned(),
        ),
        Some(RegistrationState::RequiresApproval) => (
            HelperState::RequiresApproval,
            "请在 macOS 系统设置 → 通用 → 登录项与扩展中允许 CrabHosts Helper".to_owned(),
        ),
        Some(RegistrationState::Enabled) => (
            HelperState::RegisteredUnavailable,
            format!("Helper 已注册，正在等待 XPC 服务就绪；若持续不可用请点击“重新检查”：{error}"),
        ),
        Some(RegistrationState::Unsupported) => (
            HelperState::Unsupported,
            "需要 macOS 13+ 的签名应用包".to_owned(),
        ),
        None => (
            HelperState::Unavailable,
            format!("无法连接系统写入 Helper：{error}"),
        ),
    };
    HelperStatus::new(state, message)
}

fn registration_error_status(error: &str, registration: Option<RegistrationState>) -> HelperStatus {
    match registration {
        Some(RegistrationState::RequiresApproval) => HelperStatus::new(
            HelperState::RequiresApproval,
            format!(
                "Helper 正在等待系统批准；请在 macOS 系统设置中允许后重新检查。注册接口原始信息：{error}"
            ),
        ),
        Some(RegistrationState::Enabled) => HelperStatus::new(
            HelperState::RegisteredUnavailable,
            format!(
                "Helper 注册操作返回错误，但系统仍显示已注册；请先重新检查，不要重复安装：{error}"
            ),
        ),
        _ => HelperStatus::new(
            HelperState::Unavailable,
            format!("Helper 安装失败：{error}"),
        ),
    }
}

/// Blocking Helper status probe. Call this on a worker thread, never while
/// holding the UI thread.
#[cfg(target_os = "macos")]
pub fn check_helper() -> HelperStatus {
    match crabhosts_system_client::helper_status() {
        Ok(status) => probe_status(status.protocol_version, &status.helper_version),
        Err(error) => failure_status(
            &error.to_string(),
            matches!(error, crabhosts_core::Error::HelperProtocol(_)),
            registration_state(),
        ),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn check_helper() -> HelperStatus {
    HelperStatus::new(HelperState::Unsupported, "当前平台不需要 macOS Helper")
}

/// Blocking Helper install/update or recheck. Call this on a worker thread.
///
/// `recheck_only` must be true for [`HelperState::rechecks_only`] states so a
/// pending registration is never issued twice.
#[cfg(target_os = "macos")]
pub fn register_helper(recheck_only: bool) -> HelperStatus {
    let result = if recheck_only {
        Ok(RegistrationState::RequiresApproval)
    } else {
        crabhosts_system_client::register_helper()
            .map(RegistrationState::from)
            .map_err(|error| error.to_string())
    };
    complete_registration(result, recheck_only)
}

#[cfg(not(target_os = "macos"))]
pub fn register_helper(_recheck_only: bool) -> HelperStatus {
    HelperStatus::new(HelperState::Unsupported, "当前平台不需要 macOS Helper")
}

#[cfg(target_os = "macos")]
fn registration_state() -> Option<RegistrationState> {
    crabhosts_system_client::helper_registration_status()
        .ok()
        .map(RegistrationState::from)
}

#[cfg(not(target_os = "macos"))]
fn registration_state() -> Option<RegistrationState> {
    None
}

fn complete_registration(
    result: Result<RegistrationState, String>,
    recheck_only: bool,
) -> HelperStatus {
    match result {
        Ok(RegistrationState::RequiresApproval) if recheck_only => resolve_registered_helper(),
        Ok(RegistrationState::Enabled) => resolve_registered_helper(),
        Ok(RegistrationState::RequiresApproval) => HelperStatus::new(
            HelperState::RequiresApproval,
            "请在 macOS 系统设置中允许 CrabHosts Helper，然后点击“重新检查”",
        ),
        Ok(status) => HelperStatus::new(
            HelperState::NotInstalled,
            format!("Helper 尚未启用（{}），请检查签名应用包", status.label()),
        ),
        Err(error) => registration_error_status(&error, registration_state()),
    }
}

/// SMAppService can report Enabled shortly before launchd accepts the first
/// XPC request. Poll briefly; never unregister again just because the first
/// request is not ready yet.
fn resolve_registered_helper() -> HelperStatus {
    let mut status = check_helper();
    for _ in 0..2 {
        if status.state != HelperState::RegisteredUnavailable {
            break;
        }
        poll_delay();
        status = check_helper();
    }
    status
}

#[cfg(target_os = "macos")]
fn poll_delay() {
    std::thread::sleep(std::time::Duration::from_millis(250));
}

#[cfg(not(target_os = "macos"))]
fn poll_delay() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ready_and_direct_states_allow_apply() {
        for state in [
            HelperState::Checking,
            HelperState::NotInstalled,
            HelperState::RequiresApproval,
            HelperState::RegisteredUnavailable,
            HelperState::Unavailable,
            HelperState::Unsupported,
        ] {
            assert!(!state.allows_apply(), "{state:?} must block apply");
        }
        assert!(HelperState::Ready.allows_apply());
        assert!(HelperState::Direct.allows_apply());
    }

    #[test]
    fn pending_approval_and_ready_recheck_without_reinstalling() {
        assert!(HelperState::RequiresApproval.rechecks_only());
        assert!(HelperState::RegisteredUnavailable.rechecks_only());
        for state in [
            HelperState::NotInstalled,
            HelperState::Unavailable,
            HelperState::Ready,
            HelperState::Checking,
            HelperState::Unsupported,
            HelperState::Direct,
        ] {
            assert!(!state.rechecks_only());
        }
        assert!(HelperState::NotInstalled.is_actionable());
        assert!(HelperState::RequiresApproval.is_actionable());
        assert!(HelperState::RegisteredUnavailable.is_actionable());
        assert!(HelperState::Unavailable.is_actionable());
        assert!(!HelperState::Ready.is_actionable());
        assert!(!HelperState::Direct.is_actionable());
        assert!(!HelperState::Unsupported.is_actionable());
        assert!(!HelperState::Checking.is_actionable());
    }

    #[test]
    fn probe_requires_both_the_protocol_and_the_package_version() {
        let ready = probe_status(HELPER_PROTOCOL_VERSION, env!("CARGO_PKG_VERSION"));
        assert_eq!(ready.state, HelperState::Ready);
        assert_eq!(
            ready.message,
            format!("系统写入 Helper 已就绪 · v{}", env!("CARGO_PKG_VERSION"))
        );

        let wrong_version = probe_status(HELPER_PROTOCOL_VERSION, "0.0.1");
        assert_eq!(wrong_version.state, HelperState::Unavailable);
        assert!(wrong_version.message.contains("更新 Helper"));

        let wrong_protocol = probe_status(HELPER_PROTOCOL_VERSION + 1, env!("CARGO_PKG_VERSION"));
        assert_eq!(wrong_protocol.state, HelperState::Unavailable);
    }

    #[test]
    fn failures_offer_install_or_recheck_by_registration_state() {
        let not_installed = failure_status(
            "connection invalid",
            false,
            Some(RegistrationState::NotRegistered),
        );
        assert_eq!(not_installed.state, HelperState::NotInstalled);

        let approval = failure_status(
            "connection invalid",
            false,
            Some(RegistrationState::RequiresApproval),
        );
        assert_eq!(approval.state, HelperState::RequiresApproval);
        assert!(approval.message.contains("系统设置"));

        let not_found = failure_status(
            "connection invalid",
            false,
            Some(RegistrationState::NotFound),
        );
        assert_eq!(not_found.state, HelperState::NotInstalled);

        let unsupported = failure_status(
            "connection invalid",
            false,
            Some(RegistrationState::Unsupported),
        );
        assert_eq!(unsupported.state, HelperState::Unsupported);

        let unknown = failure_status("connection invalid", false, None);
        assert_eq!(unknown.state, HelperState::Unavailable);
    }

    #[test]
    fn registered_protocol_mismatch_offers_update_instead_of_recheck() {
        let status = failure_status(
            "unsupported protocol version",
            true,
            Some(RegistrationState::Enabled),
        );
        assert_eq!(status.state, HelperState::Unavailable);
        assert!(status.message.contains("安装/更新"));
        assert!(status.message.contains("unsupported protocol version"));
    }

    #[test]
    fn registered_connection_failure_stays_recheckable() {
        let status = failure_status(
            "connection invalid",
            false,
            Some(RegistrationState::Enabled),
        );
        assert_eq!(status.state, HelperState::RegisteredUnavailable);
        assert!(status.message.contains("重新检查"));
    }

    #[test]
    fn registration_errors_never_claim_a_successful_install() {
        let approval = registration_error_status(
            "Operation not permitted",
            Some(RegistrationState::RequiresApproval),
        );
        assert_eq!(approval.state, HelperState::RequiresApproval);
        assert!(approval.message.contains("正在等待系统批准"));

        let enabled =
            registration_error_status("Operation not permitted", Some(RegistrationState::Enabled));
        assert_eq!(enabled.state, HelperState::RegisteredUnavailable);
        assert!(enabled.message.contains("不要重复安装"));

        let failed = registration_error_status("Operation not permitted", None);
        assert_eq!(failed.state, HelperState::Unavailable);
        assert!(failed.message.contains("安装失败"));
    }

    #[test]
    fn temp_hosts_path_uses_direct_mode() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::new(crabhosts_core::AppPaths::new(
            directory.path().join("config"),
            directory.path().join("hosts"),
        ));
        assert!(uses_direct_storage(&storage));
        assert_eq!(initial_status(&storage).state, HelperState::Direct);
    }
}
