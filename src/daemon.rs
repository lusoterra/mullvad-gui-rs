//! Bridge between the GPUI frontend (main thread) and the Mullvad daemon.
//!
//! A dedicated thread runs a tokio runtime. It owns a
//! `MullvadProxyClient` (the same typed Rust client `mullvad-cli` uses),
//! reconnects whenever the daemon socket drops, forwards the daemon event
//! stream, and executes commands sent from the UI. The UI side only ever
//! sees owned, `Send` messages - GPUI entities are never touched from here.

use std::time::Duration;

use futures::StreamExt;
use mullvad_management_interface::{Error as RpcError, MullvadProxyClient, client::DaemonEvent};
use mullvad_types::{
    access_method::{AccessMethod, AccessMethodSetting},
    account::{AccountData, AccountNumber, VoucherSubmission},
    custom_list::{CustomList, Id as CustomListId},
    device::{Device, DeviceId, DeviceState},
    relay_constraints::{ObfuscationSettings, RelayOverride, RelaySettings},
    settings::{DnsOptions, SettingsKeyList},
    wireguard::{PublicKey, QuantumResistantState, RotationInterval},
};
use talpid_types::net::proxy::CustomProxy;
use tokio::sync::mpsc;

pub type CmdTx = mpsc::UnboundedSender<DaemonCmd>;
pub type EventRx = mpsc::UnboundedReceiver<UiEvent>;

/// Commands the UI can ask the daemon thread to perform.
#[derive(Debug)]
pub enum DaemonCmd {
    Connect,
    Disconnect,
    Reconnect,
    Login(String),
    CreateAccount,
    Logout,
    FetchAccountData(String),
    SubmitVoucher(String),
    ClearAccountHistory,
    ListDevices(String),
    RemoveDevice {
        account: String,
        device_id: String,
    },
    UpdateDevice,
    SetRelaySettings(RelaySettings),
    SetObfuscationSettings(ObfuscationSettings),
    SetAllowLan(bool),
    SetLockdownMode(bool),
    SetAutoConnect(bool),
    SetShowBetaReleases(bool),
    SetEnableIpv6(bool),
    SetUserspaceWireguard(bool),
    SetQuantumResistant(QuantumResistantState),
    SetDaita(bool),
    SetWireguardMtu(Option<u16>),
    SetDnsOptions(DnsOptions),
    SetEnableRecents(bool),
    SetRelayOverride(RelayOverride),
    ClearRelayOverrides,
    ApplyJsonSettings(String),
    ExportJsonSettings,
    ResetSettings(SettingsKeyList),
    FactoryReset,
    CreateCustomList(String),
    DeleteCustomList(CustomListId),
    UpdateCustomList(CustomList),
    ClearCustomLists,
    AddAccessMethod {
        name: String,
        enabled: bool,
        method: AccessMethod,
    },
    UpdateAccessMethod(AccessMethodSetting),
    RemoveAccessMethod(mullvad_types::access_method::Id),
    SetAccessMethod(mullvad_types::access_method::Id),
    ClearCustomAccessMethods,
    TestAccessMethod(mullvad_types::access_method::Id),
    TestCustomAccessMethod(CustomProxy),
    FetchAccessMethods,
    FetchShadowsocksCiphers,
    GetWireguardKey,
    RotateWireguardKey,
    SetRotationInterval(Duration),
    ResetRotationInterval,
    GetSplitTunnelProcesses,
    AddSplitTunnelProcess(i32),
    RemoveSplitTunnelProcess(i32),
    ClearSplitTunnelProcesses,
    UpdateRelayLocations,
    GetMigrationEvent,
    ClearMigrationMessage,
    FetchVersionInfo,
    GetWwwAuthToken,
    StartAppUpgradeEvents,
    AppUpgrade,
    AppUpgradeAbort,
    StartLogStream,
    StopLogStream,
}

#[derive(Debug)]
pub enum LoginError {
    TooManyDevices,
    InvalidAccount,
    Other(String),
}

/// Events delivered to the UI thread.
#[derive(Debug)]
pub enum UiEvent {
    DaemonConnected,
    DaemonDisconnected(String),
    /// A daemon event-stream item (tunnel state, settings, relay list, ...).
    Daemon(DaemonEvent),
    LoginResult(Result<(), LoginError>),
    CreatedAccount(Result<String, String>),
    AccountData(Result<AccountData, String>),
    AccountHistory(Result<Option<String>, String>),
    VoucherResult(Result<VoucherSubmission, String>),
    Devices(Result<Vec<Device>, String>),
    AccessMethods(Result<Vec<AccessMethodSetting>, String>),
    AccessMethodTest(Result<bool, String>),
    WireguardKey(Result<PublicKey, String>),
    SplitProcesses(Result<Vec<i32>, String>),
    ExportedJsonSettings(Result<String, String>),
    ShadowsocksCiphers(Vec<String>),
    DaemonVersion(String),
    WwwAuthToken(Result<String, String>),
    MigrationPending(bool),
    AppUpgradeProgress(String),
    LogLine(String),
    /// A fire-and-forget command failed; `context` names the operation.
    CommandError(String),
}

fn err_string(e: &RpcError) -> String {
    format!("{e}")
}

fn map_login_error(e: RpcError) -> LoginError {
    match e {
        RpcError::TooManyDevices => LoginError::TooManyDevices,
        RpcError::InvalidAccount => LoginError::InvalidAccount,
        other => LoginError::Other(err_string(&other)),
    }
}

/// Spawn the daemon bridge thread. Returns the command sender for the UI;
/// incoming UI events are delivered on the returned receiver.
pub fn spawn_bridge() -> (CmdTx, EventRx) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<DaemonCmd>();
    let (event_tx, event_rx) = mpsc::unbounded_channel::<UiEvent>();
    std::thread::Builder::new()
        .name("mullvad-daemon-bridge".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("failed to build tokio runtime");
            runtime.block_on(run(cmd_rx, event_tx));
        })
        .expect("failed to spawn daemon bridge thread");
    (cmd_tx, event_rx)
}

async fn run(
    mut cmd_rx: mpsc::UnboundedReceiver<DaemonCmd>,
    event_tx: mpsc::UnboundedSender<UiEvent>,
) {
    // Outer loop: (re)connect to the daemon whenever the connection drops.
    'reconnect: loop {
        let mut client = match MullvadProxyClient::new().await {
            Ok(c) => c,
            Err(e) => {
                let _ = event_tx.send(UiEvent::DaemonDisconnected(format!(
                    "Could not connect to the Mullvad daemon: {e}"
                )));
                // Keep draining (discarding) commands so senders don't error
                // while we wait, then retry.
                tokio::select! {
                    Some(_cmd) = cmd_rx.recv() => {
                        let _ = event_tx.send(UiEvent::CommandError(
                            "Not connected to the Mullvad daemon".into(),
                        ));
                    }
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                }
                continue 'reconnect;
            }
        };

        let _ = event_tx.send(UiEvent::DaemonConnected);

        // Initial snapshot, delivered as ordinary daemon events.
        if let Ok(state) = client.get_tunnel_state().await {
            let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::TunnelState(state)));
        }
        if let Ok(settings) = client.get_settings().await {
            let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::Settings(settings)));
        }
        if let Ok(list) = client.get_relay_locations().await {
            let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::RelayList(list)));
        }
        if let Ok(info) = client.get_version_info().await {
            let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::AppVersionInfo(info)));
        }
        if let Ok(v) = client.get_current_version().await {
            let _ = event_tx.send(UiEvent::DaemonVersion(v));
        }
        if let Ok(device) = client.get_device().await {
            let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::Device(
                mullvad_types::device::DeviceEvent {
                    cause: mullvad_types::device::DeviceEventCause::Updated,
                    new_state: device,
                },
            )));
        }
        match client.get_account_history().await {
            Ok(h) => {
                let _ = event_tx.send(UiEvent::AccountHistory(Ok(h.map(|a| a.to_string()))));
            }
            Err(e) => {
                let _ = event_tx.send(UiEvent::AccountHistory(Err(err_string(&e))));
            }
        }
        // Raw-client extras that MullvadProxyClient does not wrap.
        {
            let tx = event_tx.clone();
            tokio::spawn(async move {
                if let Ok(mut raw) =
                    mullvad_management_interface::new_management_service_client().await
                {
                    if let Ok(resp) = raw.get_migration_event(()).await {
                        let pending = resp.into_inner().scenario != Some(0);
                        let _ = tx.send(UiEvent::MigrationPending(pending));
                    }
                }
            });
        }

        let mut event_client = client.clone();
        let mut stream = match event_client.events_listen().await {
            Ok(s) => s,
            Err(e) => {
                let _ = event_tx.send(UiEvent::DaemonDisconnected(format!(
                    "Event stream failed: {e}"
                )));
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue 'reconnect;
            }
        };

        let mut log_task: Option<tokio::task::JoinHandle<()>> = None;
        let mut upgrade_task: Option<tokio::task::JoinHandle<()>> = None;

        // Inner loop: multiplex daemon events and UI commands.
        'connected: loop {
            tokio::select! {
                ev = stream.next() => {
                    match ev {
                        Some(Ok(event)) => {
                            let _ = event_tx.send(UiEvent::Daemon(event));
                        }
                        Some(Err(e)) => {
                            let _ = event_tx.send(UiEvent::DaemonDisconnected(format!(
                                "Daemon event stream error: {e}"
                            )));
                            if let Some(t) = log_task.take() { t.abort(); }
                            if let Some(t) = upgrade_task.take() { t.abort(); }
                            continue 'reconnect;
                        }
                        None => {
                            let _ = event_tx.send(UiEvent::DaemonDisconnected(
                                "Daemon event stream ended".into(),
                            ));
                            continue 'reconnect;
                        }
                    }
                }
                cmd = cmd_rx.recv() => {
                    let Some(cmd) = cmd else { return };
                    match execute(&mut client, cmd, &event_tx, &mut log_task, &mut upgrade_task).await {
                        Ok(()) => {}
                        Err(conn_lost) if conn_lost => {
                            continue 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
            }
        }
    }
}

/// Execute one command. Returns Err(true) if the connection appears lost and
/// the outer loop should reconnect, Err(false) for ordinary command errors
/// (already reported to the UI).
async fn execute(
    client: &mut MullvadProxyClient,
    cmd: DaemonCmd,
    event_tx: &mpsc::UnboundedSender<UiEvent>,
    log_task: &mut Option<tokio::task::JoinHandle<()>>,
    upgrade_task: &mut Option<tokio::task::JoinHandle<()>>,
) -> Result<(), bool> {
    macro_rules! fire {
        ($expr:expr, $ctx:expr) => {
            match $expr.await {
                Ok(_) => Ok(()),
                Err(e) => {
                    let _ = event_tx.send(UiEvent::CommandError(format!(
                        "{}: {}",
                        $ctx,
                        err_string(&e)
                    )));
                    Err(is_conn_error(&e))
                }
            }
        };
    }

    match cmd {
        DaemonCmd::Connect => fire!(client.connect_tunnel(), "Connect"),
        DaemonCmd::Disconnect => fire!(client.disconnect_tunnel("gui-rs disconnect"), "Disconnect"),
        DaemonCmd::Reconnect => fire!(client.reconnect_tunnel(), "Reconnect"),
        DaemonCmd::Login(number) => {
            let acc = AccountNumber::from(number);
            match client.login_account(acc).await {
                Ok(()) => {
                    let _ = event_tx.send(UiEvent::LoginResult(Ok(())));
                    Ok(())
                }
                Err(e) => {
                    let lost = is_conn_error(&e);
                    let _ = event_tx.send(UiEvent::LoginResult(Err(map_login_error(e))));
                    Err(lost)
                }
            }
        }
        DaemonCmd::CreateAccount => match client.create_new_account().await {
            Ok(acc) => {
                let _ = event_tx.send(UiEvent::CreatedAccount(Ok(acc.to_string())));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::CreatedAccount(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::Logout => fire!(client.logout_account("gui-rs logout"), "Logout"),
        DaemonCmd::FetchAccountData(number) => {
            match client.get_account_data(AccountNumber::from(number)).await {
                Ok(d) => {
                    let _ = event_tx.send(UiEvent::AccountData(Ok(d)));
                    Ok(())
                }
                Err(e) => {
                    let lost = is_conn_error(&e);
                    let _ = event_tx.send(UiEvent::AccountData(Err(err_string(&e))));
                    Err(lost)
                }
            }
        }
        DaemonCmd::SubmitVoucher(code) => match client.submit_voucher(code).await {
            Ok(v) => {
                let _ = event_tx.send(UiEvent::VoucherResult(Ok(v)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::VoucherResult(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::ClearAccountHistory => {
            fire!(client.clear_account_history(), "Clear account history")
        }
        DaemonCmd::ListDevices(number) => {
            match client.list_devices(AccountNumber::from(number)).await {
                Ok(d) => {
                    let _ = event_tx.send(UiEvent::Devices(Ok(d)));
                    Ok(())
                }
                Err(e) => {
                    let lost = is_conn_error(&e);
                    let _ = event_tx.send(UiEvent::Devices(Err(err_string(&e))));
                    Err(lost)
                }
            }
        }
        DaemonCmd::RemoveDevice { account, device_id } => {
            let acc = AccountNumber::from(account);
            let dev = DeviceId::from(device_id);
            fire!(client.remove_device(acc, dev), "Remove device")
        }
        DaemonCmd::UpdateDevice => fire!(client.update_device(), "Update device"),
        DaemonCmd::SetRelaySettings(s) => fire!(client.set_relay_settings(s), "Set relay settings"),
        DaemonCmd::SetObfuscationSettings(s) => {
            fire!(
                client.set_obfuscation_settings(s),
                "Set obfuscation settings"
            )
        }
        DaemonCmd::SetAllowLan(v) => fire!(client.set_allow_lan(v), "Allow LAN"),
        DaemonCmd::SetLockdownMode(v) => fire!(client.set_lockdown_mode(v), "Lockdown mode"),
        DaemonCmd::SetAutoConnect(v) => fire!(client.set_auto_connect(v), "Auto-connect"),
        DaemonCmd::SetShowBetaReleases(v) => {
            fire!(client.set_show_beta_releases(v), "Beta releases")
        }
        DaemonCmd::SetEnableIpv6(v) => fire!(client.set_enable_ipv6(v), "Enable IPv6"),
        DaemonCmd::SetUserspaceWireguard(v) => {
            fire!(client.set_userspace_wireguard(v), "Userspace WireGuard")
        }
        DaemonCmd::SetQuantumResistant(v) => {
            fire!(
                client.set_quantum_resistant_tunnel(v),
                "Quantum-resistant tunnel"
            )
        }
        DaemonCmd::SetDaita(v) => fire!(client.set_daita_settings(v), "DAITA"),
        DaemonCmd::SetWireguardMtu(v) => fire!(client.set_wireguard_mtu(v), "WireGuard MTU"),
        DaemonCmd::SetDnsOptions(v) => fire!(client.set_dns_options(v), "DNS options"),
        DaemonCmd::SetEnableRecents(v) => match raw_set_enable_recents(v).await {
            Ok(()) => Ok(()),
            Err(msg) => {
                let _ = event_tx.send(UiEvent::CommandError(msg));
                Err(false)
            }
        },
        DaemonCmd::SetRelayOverride(o) => fire!(client.set_relay_override(o), "Server IP override"),
        DaemonCmd::ClearRelayOverrides => {
            fire!(
                client.clear_all_relay_overrides(),
                "Clear server IP overrides"
            )
        }
        DaemonCmd::ApplyJsonSettings(json) => {
            fire!(client.apply_json_settings(json), "Import settings")
        }
        DaemonCmd::ExportJsonSettings => match client.export_json_settings().await {
            Ok(s) => {
                let _ = event_tx.send(UiEvent::ExportedJsonSettings(Ok(s)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::ExportedJsonSettings(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::ResetSettings(keys) => fire!(client.reset_settings(keys), "Reset settings"),
        DaemonCmd::FactoryReset => fire!(client.factory_reset(), "Factory reset"),
        DaemonCmd::CreateCustomList(name) => {
            fire!(client.create_custom_list(name), "Create custom list")
        }
        DaemonCmd::DeleteCustomList(id) => {
            fire!(client.delete_custom_list(id), "Delete custom list")
        }
        DaemonCmd::UpdateCustomList(list) => {
            fire!(client.update_custom_list(list), "Update custom list")
        }
        DaemonCmd::ClearCustomLists => fire!(client.clear_custom_lists(), "Clear custom lists"),
        DaemonCmd::AddAccessMethod {
            name,
            enabled,
            method,
        } => {
            fire!(
                client.add_access_method(name, enabled, method),
                "Add API access method"
            )
        }
        DaemonCmd::UpdateAccessMethod(s) => {
            fire!(client.update_access_method(s), "Update API access method")
        }
        DaemonCmd::RemoveAccessMethod(id) => {
            fire!(client.remove_access_method(id), "Remove API access method")
        }
        DaemonCmd::SetAccessMethod(id) => {
            fire!(client.set_access_method(id), "Set API access method")
        }
        DaemonCmd::ClearCustomAccessMethods => {
            fire!(
                client.clear_custom_access_methods(),
                "Clear custom API access methods"
            )
        }
        DaemonCmd::TestAccessMethod(id) => match client.test_api_access_method(id).await {
            Ok(ok) => {
                let _ = event_tx.send(UiEvent::AccessMethodTest(Ok(ok)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::AccessMethodTest(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::TestCustomAccessMethod(p) => match client.test_custom_api_access_method(p).await
        {
            Ok(ok) => {
                let _ = event_tx.send(UiEvent::AccessMethodTest(Ok(ok)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::AccessMethodTest(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::FetchAccessMethods => match client.get_api_access_methods().await {
            Ok(m) => {
                let _ = event_tx.send(UiEvent::AccessMethods(Ok(m)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::AccessMethods(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::FetchShadowsocksCiphers => {
            let ciphers = raw_shadowsocks_ciphers().await;
            let _ = event_tx.send(UiEvent::ShadowsocksCiphers(ciphers));
            Ok(())
        }
        DaemonCmd::GetWireguardKey => match client.get_wireguard_key().await {
            Ok(k) => {
                let _ = event_tx.send(UiEvent::WireguardKey(Ok(k)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::WireguardKey(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::RotateWireguardKey => {
            fire!(client.rotate_wireguard_key(), "Rotate WireGuard key")
        }
        DaemonCmd::SetRotationInterval(d) => match RotationInterval::new(d) {
            Ok(iv) => fire!(
                client.set_wireguard_rotation_interval(iv),
                "Key rotation interval"
            ),
            Err(e) => {
                let _ = event_tx.send(UiEvent::CommandError(format!(
                    "Invalid rotation interval: {e:?}"
                )));
                Err(false)
            }
        },
        DaemonCmd::ResetRotationInterval => {
            fire!(
                client.reset_wireguard_rotation_interval(),
                "Reset key rotation"
            )
        }
        DaemonCmd::GetSplitTunnelProcesses => match client.get_split_tunnel_processes().await {
            Ok(p) => {
                let _ = event_tx.send(UiEvent::SplitProcesses(Ok(p)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::SplitProcesses(Err(err_string(&e))));
                Err(lost)
            }
        },
        DaemonCmd::AddSplitTunnelProcess(pid) => {
            fire!(client.add_split_tunnel_process(pid), "Exclude process")
        }
        DaemonCmd::RemoveSplitTunnelProcess(pid) => {
            fire!(client.remove_split_tunnel_process(pid), "Include process")
        }
        DaemonCmd::ClearSplitTunnelProcesses => {
            fire!(
                client.clear_split_tunnel_processes(),
                "Clear split tunneling"
            )
        }
        DaemonCmd::UpdateRelayLocations => {
            fire!(client.update_relay_locations(), "Update relay locations")
        }
        DaemonCmd::GetMigrationEvent => {
            let _ = event_tx.send(UiEvent::MigrationPending(raw_migration_pending().await));
            Ok(())
        }
        DaemonCmd::ClearMigrationMessage => match raw_clear_migration().await {
            Ok(()) => Ok(()),
            Err(msg) => {
                let _ = event_tx.send(UiEvent::CommandError(msg));
                Err(false)
            }
        },
        DaemonCmd::FetchVersionInfo => match client.get_version_info().await {
            Ok(info) => {
                let _ = event_tx.send(UiEvent::Daemon(DaemonEvent::AppVersionInfo(info)));
                Ok(())
            }
            Err(e) => {
                let lost = is_conn_error(&e);
                let _ = event_tx.send(UiEvent::CommandError(format!(
                    "Version check failed: {}",
                    err_string(&e)
                )));
                Err(lost)
            }
        },
        DaemonCmd::GetWwwAuthToken => {
            let token = raw_www_auth_token().await;
            let _ = event_tx.send(UiEvent::WwwAuthToken(token));
            Ok(())
        }
        DaemonCmd::StartAppUpgradeEvents => {
            if upgrade_task.is_none() {
                let tx = event_tx.clone();
                *upgrade_task = Some(tokio::spawn(async move {
                    raw_app_upgrade_events(tx).await;
                }));
            }
            Ok(())
        }
        DaemonCmd::AppUpgrade => match raw_app_upgrade().await {
            Ok(()) => Ok(()),
            Err(msg) => {
                let _ = event_tx.send(UiEvent::CommandError(msg));
                Err(false)
            }
        },
        DaemonCmd::AppUpgradeAbort => {
            let _ = raw_app_upgrade_abort().await;
            Ok(())
        }
        DaemonCmd::StartLogStream => {
            if log_task.is_none() {
                let tx = event_tx.clone();
                let mut c = client.clone();
                *log_task = Some(tokio::spawn(async move {
                    match c.log_listen().await {
                        Ok(stream) => {
                            let mut stream = Box::pin(stream);
                            while let Some(item) = stream.next().await {
                                match item {
                                    Ok(line) => {
                                        if tx.send(UiEvent::LogLine(line)).is_err() {
                                            break;
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(_) => {}
                    }
                }));
            }
            Ok(())
        }
        DaemonCmd::StopLogStream => {
            if let Some(t) = log_task.take() {
                t.abort();
            }
            Ok(())
        }
    }
}

fn is_conn_error(e: &RpcError) -> bool {
    match e {
        RpcError::GrpcTransportError(_) => true,
        RpcError::Rpc(status) => status.code() == mullvad_management_interface::Code::Unavailable,
        _ => false,
    }
}

// ---------- Raw tonic calls for RPCs without a MullvadProxyClient wrapper ----------

async fn raw_client() -> Option<mullvad_management_interface::ManagementServiceClient> {
    mullvad_management_interface::new_management_service_client()
        .await
        .ok()
}

async fn raw_set_enable_recents(enabled: bool) -> Result<(), String> {
    let mut raw = raw_client().await.ok_or("No daemon connection")?;
    raw.set_enable_recents(enabled)
        .await
        .map_err(|e| format!("Set recents: {e}"))?;
    Ok(())
}

async fn raw_migration_pending() -> bool {
    let Some(mut raw) = raw_client().await else {
        return false;
    };
    match raw.get_migration_event(()).await {
        Ok(resp) => resp.into_inner().scenario != Some(0),
        Err(_) => false,
    }
}

async fn raw_clear_migration() -> Result<(), String> {
    let mut raw = raw_client().await.ok_or("No daemon connection")?;
    raw.clear_migration_message(())
        .await
        .map_err(|e| format!("Clear migration: {e}"))?;
    Ok(())
}

async fn raw_shadowsocks_ciphers() -> Vec<String> {
    let Some(mut raw) = raw_client().await else {
        return Vec::new();
    };
    match raw.shadowsocks_ciphers(()).await {
        Ok(resp) => resp
            .into_inner()
            .ciphers
            .into_iter()
            .map(|c| c.name)
            .collect(),
        Err(_) => Vec::new(),
    }
}

async fn raw_app_upgrade_events(tx: mpsc::UnboundedSender<UiEvent>) {
    let Some(mut raw) = raw_client().await else {
        return;
    };
    let Ok(resp) = raw.app_upgrade_events_listen(()).await else {
        return;
    };
    let mut stream = resp.into_inner();
    while let Some(item) = stream.next().await {
        match item {
            Ok(ev) => {
                let _ = tx.send(UiEvent::AppUpgradeProgress(describe_upgrade_event(
                    &ev.event,
                )));
            }
            Err(_) => break,
        }
    }
}

fn describe_upgrade_event(
    ev: &Option<mullvad_management_interface::types::app_upgrade_event::Event>,
) -> String {
    use mullvad_management_interface::types::app_upgrade_event::Event;
    match ev {
        Some(Event::DownloadStarting(_)) => "Downloading update…".into(),
        Some(Event::DownloadProgress(p)) => format!("Downloading update… {}%", p.progress),
        Some(Event::UpgradeAborted(_)) => "Upgrade aborted".into(),
        Some(Event::VerifyingInstaller(_)) => "Verifying installer…".into(),
        Some(Event::VerifiedInstaller(_)) => "Installer verified".into(),
        Some(Event::Error(_)) => "Upgrade failed".into(),
        None => "…".into(),
    }
}

async fn raw_www_auth_token() -> Result<String, String> {
    let mut raw = raw_client().await.ok_or("No daemon connection")?;
    let resp = raw
        .get_www_auth_token(())
        .await
        .map_err(|e| format!("{e}"))?;
    Ok(resp.into_inner())
}

async fn raw_app_upgrade() -> Result<(), String> {
    let mut raw = raw_client().await.ok_or("No daemon connection")?;
    raw.app_upgrade(())
        .await
        .map_err(|e| format!("App upgrade: {e}"))?;
    Ok(())
}

async fn raw_app_upgrade_abort() -> Result<(), String> {
    let mut raw = raw_client().await.ok_or("No daemon connection")?;
    raw.app_upgrade_abort(())
        .await
        .map_err(|e| format!("App upgrade abort: {e}"))?;
    Ok(())
}

// Keep these types referenced (they are part of the public bridge surface).
#[allow(dead_code)]
fn _assert_types(_: DeviceState, _: &dyn std::fmt::Debug) {}
