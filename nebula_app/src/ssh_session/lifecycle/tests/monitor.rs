//! 资源与 GPU 监控复用已认证 SSH 传输的回归；Windows 无 POSIX sh 时走 PowerShell。

use super::*;

/// 已认证的监控直接复用传输；原标识无需可再次解析，超时仅关闭查询通道。
#[test]
fn connected_monitor_probe_skips_resolution_and_keeps_the_terminal_connection() {
    check(async {
        let fixture = Fixture::new(Mode::CompletionMetadata).await;
        let destination = format!("monitor <connected {}>", fixture.route.destination.port);
        let budget = Duration::from_secs(1);
        assert!(
            crate::ssh_session::exec_capture_connected(&destination, "probe", &[], budget, 1024)
                .await
                .is_err()
        );
        let acquired = fixture.connect().await;
        {
            let mut pool = crate::ssh_session::connection_pool().lock().await;
            pool.get_mut(&fixture.route.pool_key()).unwrap().destination = destination.clone();
        }
        assert!(
            SshDestination::parse(&destination).is_err(),
            "this fixture cannot use the address resolution path"
        );
        // 真实接口必须能跨 GPUI/SSH 执行器，不能只在当前线程的测试运行时通过。
        fn assert_send<T: Send>(_: &T) {}
        let first_query =
            crate::ssh_session::exec_capture_connected(&destination, "probe", &[], budget, 1024);
        assert_send(&first_query);
        let first = first_query.await.unwrap();
        assert!(first.starts_with("refs/heads/"));
        assert!(
            crate::ssh_session::exec_capture_connected(&destination, "probe", &[], budget, 4)
                .await
                .is_err()
        );
        assert!(
            crate::ssh_session::exec_capture_connected(
                &destination,
                "hang",
                &[],
                Duration::from_millis(40),
                1024
            )
            .await
            .is_err()
        );
        assert!(
            !acquired.session.is_closed(),
            "query failure must not close the interactive transport"
        );
        assert_eq!(
            crate::ssh_session::exec_capture_connected(&destination, "probe", &[], budget, 1024)
                .await
                .unwrap(),
            first
        );
        let duplicate = format!("monitor-duplicate-{}", fixture.route.destination.port);
        {
            let mut pool = crate::ssh_session::connection_pool().lock().await;
            pool.insert(
                duplicate.clone(),
                crate::ssh_session::PooledSession::new(
                    acquired.session.clone(),
                    destination.clone(),
                ),
            );
        }
        let ambiguous =
            crate::ssh_session::exec_capture_connected(&destination, "probe", &[], budget, 1024)
                .await;
        crate::ssh_session::connection_pool().lock().await.remove(&duplicate);
        assert!(ambiguous.is_err(), "multiple active routes must not be guessed");
        fixture.forget(&acquired.session).await;
    });
}

/// Windows SSH 没有 sh 时，资源采集仍须复用已认证连接，并缓存已验证的采集方式。
#[test]
fn windows_ssh_resource_monitor_reads_without_posix_shell() {
    check(async {
        let mut fixture = Fixture::new(Mode::WindowsMonitor).await;
        let acquired = fixture.connect().await;
        let destination = fixture.route.destination.original.clone();
        let mut sampler = crate::resource_monitor::RemoteSampler::default();
        let snapshot = sampler
            .read(&destination)
            .await
            .expect("Windows SSH resource monitoring must not require sh or /proc");
        assert_eq!(snapshot.cpu_percent, Some(25.0));
        assert_eq!(snapshot.memory.used, 4096);
        sampler.read(&destination).await.unwrap();
        let commands: Vec<_> = std::iter::from_fn(|| fixture.data.try_recv().ok()).collect();
        assert_eq!(commands.len(), 3, "the second sample must not retry the missing sh");
        assert_eq!(commands[0], b"sh -s");
        assert!(!acquired.session.is_closed());
        fixture.forget(&acquired.session).await;
    });
}

/// Windows SSH 的 GPU 查询须使用 Windows 可执行程序，不依赖 sh 的 PATH 和语法。
#[test]
fn windows_ssh_gpu_monitor_reads_without_posix_shell() {
    check(async {
        let mut fixture = Fixture::new(Mode::WindowsMonitor).await;
        let acquired = fixture.connect().await;
        let destination = fixture.route.destination.original.clone();
        let mut sampler = crate::resource_monitor::gpu::RemoteSampler::default();
        let devices = sampler
            .read(&destination)
            .await
            .expect("Windows SSH GPU monitoring must not require sh");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].utilization, Some(36.0));
        sampler.read(&destination).await.unwrap();
        let commands: Vec<_> = std::iter::from_fn(|| fixture.data.try_recv().ok()).collect();
        assert_eq!(commands.len(), 3, "the second GPU sample must use the known Windows query");
        assert_eq!(commands[0], b"sh -s");
        assert!(!acquired.session.is_closed());
        fixture.forget(&acquired.session).await;
    });
}

/// Windows CIM 冷启动及常规采样可以超过旧三秒限时，仍受各自的明确预算约束。
#[test]
fn windows_ssh_monitor_has_distinct_cold_and_warm_budgets() {
    check(async {
        let fixture = Fixture::new(Mode::WindowsMonitorSlow).await;
        let acquired = fixture.connect().await;
        let mut sampler = crate::resource_monitor::RemoteSampler::default();
        for _ in 0..2 {
            assert!(sampler.read(&fixture.route.destination.original).await.is_ok());
        }
        fixture.forget(&acquired.session).await;
    });
}

/// 查询失败后重新识别环境，不能让失效缓存把后续采样永久困在错误命令上。
#[test]
fn windows_ssh_monitor_retries_detection_after_a_failed_query() {
    check(async {
        let mut fixture = Fixture::new(Mode::WindowsMonitorFlaky).await;
        let acquired = fixture.connect().await;
        let mut sampler = crate::resource_monitor::RemoteSampler::default();
        let destination = &fixture.route.destination.original;
        assert!(sampler.read(destination).await.is_ok());
        assert!(sampler.read(destination).await.is_err());
        assert!(sampler.read(destination).await.is_ok());
        let commands: Vec<_> = std::iter::from_fn(|| fixture.data.try_recv().ok()).collect();
        assert_eq!(commands.len(), 5);
        assert_eq!(commands[3], b"sh -s");
        assert!(!acquired.session.is_closed());
        fixture.forget(&acquired.session).await;
    });
}

/// 关闭面板可取消 Windows 冷查询，之后仍能在原认证传输上继续采样。
#[test]
fn windows_ssh_monitor_cancellation_keeps_the_authenticated_transport() {
    check(async {
        let mut fixture = Fixture::new(Mode::WindowsMonitorCancelled).await;
        let acquired = fixture.connect().await;
        let mut sampler = crate::resource_monitor::RemoteSampler::default();
        let destination = fixture.route.destination.original.clone();
        {
            let query = sampler.read(&destination);
            tokio::pin!(query);
            loop {
                tokio::select! {
                    result = &mut query => panic!("query must remain pending before cancellation: {result:?}"),
                    command = fixture.data.recv() => {
                        if command.unwrap().starts_with(b"powershell.exe ") { break; }
                    },
                }
            }
        }
        assert!(sampler.read(&destination).await.is_ok());
        assert!(!acquired.session.is_closed());
        fixture.forget(&acquired.session).await;
    });
}

/// Linux 正常响应不新增 Windows 探测或额外查询，保持原有低成本采样路径。
#[test]
fn linux_ssh_monitor_keeps_one_exec_per_sample() {
    check(async {
        let mut fixture = Fixture::new(Mode::LinuxMonitor).await;
        let acquired = fixture.connect().await;
        let mut sampler = crate::resource_monitor::RemoteSampler::default();
        for _ in 0..2 {
            let snapshot = sampler.read(&fixture.route.destination.original).await.unwrap();
            assert_eq!(snapshot.memory.total, 1024 * 1024);
        }
        let commands: Vec<_> = std::iter::from_fn(|| fixture.data.try_recv().ok())
            .filter_map(|data| data.strip_prefix(b"MONITOR_EXEC:").map(|command| command.to_vec()))
            .collect();
        assert_eq!(commands, vec![b"sh -s".to_vec(), b"sh -s".to_vec()]);
        fixture.forget(&acquired.session).await;
    });
}
