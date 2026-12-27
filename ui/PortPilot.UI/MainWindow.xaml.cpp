#include "pch.h"
#include "MainWindow.xaml.h"
#if __has_include("MainWindow.g.cpp")
#include "MainWindow.g.cpp"
#endif
#if __has_include("MainWindow.xaml.g.hpp")
#include "MainWindow.xaml.g.hpp"
#endif

using namespace winrt;
using namespace winrt::Windows::Foundation;
using namespace winrt::Windows::Data::Json;
using namespace winrt::Windows::ApplicationModel::DataTransfer;
using namespace winrt::Microsoft::UI::Xaml;
using namespace winrt::Microsoft::UI::Xaml::Controls;
using namespace winrt::Microsoft::UI::Xaml::Media;
using namespace PortPilotCore;

namespace winrt::PortPilot::implementation
{
    namespace
    {
        std::wstring JsonStr(JsonObject const& obj, wchar_t const* key, std::wstring const& def = L"")
        {
            if (obj && obj.HasKey(key))
            {
                auto v = obj.Lookup(key);
                if (v.ValueType() == JsonValueType::String)
                    return std::wstring(v.GetString());
            }
            return def;
        }

        bool JsonBool(JsonObject const& obj, wchar_t const* key, bool def = false)
        {
            if (obj && obj.HasKey(key))
            {
                auto v = obj.Lookup(key);
                if (v.ValueType() == JsonValueType::Boolean)
                    return v.GetBoolean();
            }
            return def;
        }

        double JsonNum(JsonObject const& obj, wchar_t const* key, double def = 0.0)
        {
            if (obj && obj.HasKey(key))
            {
                auto v = obj.Lookup(key);
                if (v.ValueType() == JsonValueType::Number)
                    return v.GetNumber();
            }
            return def;
        }

        std::wstring ToLower(std::wstring s)
        {
            std::transform(s.begin(), s.end(), s.begin(), [](wchar_t c) { return (wchar_t)towlower(c); });
            return s;
        }

        Brush ThemeBrush(wchar_t const* key)
        {
            auto res = Application::Current().Resources();
            if (res.HasKey(box_value(key)))
            {
                if (auto b = res.Lookup(box_value(key)).try_as<Brush>())
                    return b;
            }
            return SolidColorBrush(winrt::Microsoft::UI::Colors::Transparent());
        }

        std::wstring GetExeDirectory()
        {
            wchar_t exePath[MAX_PATH] = {};
            GetModuleFileNameW(nullptr, exePath, MAX_PATH);
            std::wstring dir(exePath);
            auto slash = dir.find_last_of(L"\\/");
            return (slash != std::wstring::npos) ? dir.substr(0, slash + 1) : L"";
        }
    }

    MainWindow::MainWindow()
    {
        InitializeComponent();

        // Official WinUI 3 Extended TitleBar setup (Windows App SDK 1.7)
        ExtendsContentIntoTitleBar(true);
        SetTitleBar(AppTitleBar());

        std::wstring exeDir = GetExeDirectory();
        std::wstring icoPath = exeDir + L"Assets\\PortPilot.ico";
        std::wstring pngPath = exeDir + L"Assets\\PortPilot.png";

        if (GetFileAttributesW(pngPath.c_str()) != INVALID_FILE_ATTRIBUTES)
        {
            std::wstring pngUri = L"file:///" + pngPath;
            std::replace(pngUri.begin(), pngUri.end(), L'\\', L'/');
            TitleBarIconSource().ImageSource(Microsoft::UI::Xaml::Media::Imaging::BitmapImage(Uri(pngUri)));
        }

        if (auto appWindow = this->AppWindow())
        {
            appWindow.Resize({ 1220, 800 });
            if (GetFileAttributesW(icoPath.c_str()) != INVALID_FILE_ATTRIBUTES)
            {
                appWindow.SetIcon(icoPath);
            }
            if (auto tb = appWindow.TitleBar())
            {
                tb.PreferredHeightOption(Microsoft::UI::Windowing::TitleBarHeightOption::Tall);
                tb.PreferredTheme(Microsoft::UI::Windowing::TitleBarTheme::UseDefaultAppMode);
            }
        }

        // Strict non-resident lifecycle: closing the window shuts down Rust core & exits immediately.
        this->Closed([this](IInspectable const&, WindowEventArgs const&) {
            m_core.StopStream("all");
            m_core.Shutdown();
        });

        // Initialize Rust core engine
        std::wstring initErr;
        if (!m_core.Initialize([this](std::string const& ev) { HandleStreamEvent(ev); }, initErr))
        {
            ShowInfo(InfoBarSeverity::Error, L"核心初始化失败", initErr);
            return;
        }

        // Default select Ports page & History sub-tab
        TabHistoryBtn().IsChecked(true);
        if (NavView().MenuItems().Size() > 0)
        {
            NavView().SelectedItem(NavView().MenuItems().GetAt(0));
        }

        // Start lightweight traffic stream while window is open
        m_core.StartStream("traffic");
        LoadDashboardAndProxies();
    }

    void MainWindow::OnTitleBarPaneToggleRequested(TitleBar const&, IInspectable const&)
    {
        NavView().IsPaneOpen(!NavView().IsPaneOpen());
    }

    void MainWindow::SetBusy(bool busy)
    {
        BusyRing().IsActive(busy);
        BusyRing().Visibility(busy ? Visibility::Visible : Visibility::Collapsed);
    }

    void MainWindow::ShowInfo(InfoBarSeverity severity, std::wstring const& title, std::wstring const& message)
    {
        GlobalInfoBar().Severity(severity);
        GlobalInfoBar().Title(title);
        GlobalInfoBar().Message(message);
        GlobalInfoBar().IsOpen(true);
    }

    void MainWindow::CopyToClipboard(std::wstring const& text)
    {
        DataPackage pkg;
        pkg.SetText(text);
        Clipboard::SetContent(pkg);
    }

    void MainWindow::OpenFolderInExplorer(std::wstring const& folderPath)
    {
        if (!folderPath.empty())
        {
            ShellExecuteW(nullptr, L"open", folderPath.c_str(), nullptr, nullptr, SW_SHOWNORMAL);
        }
    }

    void MainWindow::HandleStreamEvent(std::string const& eventJson)
    {
        auto dq = this->DispatcherQueue();
        if (!dq) return;
        dq.TryEnqueue([this, eventJson]() {
            try
            {
                auto obj = JsonObject::Parse(CoreBridge::Utf8ToWide(eventJson));
                auto kind = JsonStr(obj, L"kind");
                if (!obj.HasKey(L"payload")) return;
                auto payload = obj.Lookup(L"payload").GetObject();

                if (kind == L"traffic")
                {
                    uint64_t up = (uint64_t)JsonNum(payload, L"up");
                    uint64_t down = (uint64_t)JsonNum(payload, L"down");
                    std::wstring speedStr = L"↑ " + CoreBridge::FormatSpeed(up) + L"  ↓ " + CoreBridge::FormatSpeed(down);
                    LiveSpeedText().Text(speedStr);
                    if (m_currentPage == L"connections")
                    {
                        ConnUpSpeedText().Text(CoreBridge::FormatSpeed(up));
                        ConnDownSpeedText().Text(CoreBridge::FormatSpeed(down));
                    }
                }
                else if (kind == L"connections" && m_currentPage == L"connections")
                {
                    m_cachedConnections = payload;
                    RenderConnectionsList();
                }
                else if (kind == L"logs" && m_coreLogStreaming)
                {
                    std::wstring level = JsonStr(payload, L"type", L"info");
                    std::wstring text = JsonStr(payload, L"payload");
                    m_coreLogLines.push_back(L"[" + level + L"] " + text);
                    if (m_coreLogLines.size() > 300)
                    {
                        m_coreLogLines.erase(m_coreLogLines.begin());
                    }
                    std::wostringstream oss;
                    for (auto const& l : m_coreLogLines) oss << l << L"\r\n";
                    CoreLogsTextBox().Text(oss.str());
                }
            }
            catch (...) {}
        });
    }

    void MainWindow::OnReconnectClick(IInspectable const&, RoutedEventArgs const&)
    {
        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "reconnect", "{}", [this](bool ok, IJsonValue, std::wstring err) {
            SetBusy(false);
            if (ok)
            {
                ShowInfo(InfoBarSeverity::Success, L"已重连", L"成功连接到 Clash Verge Rev / Mihomo 内核。");
                m_core.StartStream("traffic");
                LoadDashboardAndProxies();
            }
            else
            {
                ShowInfo(InfoBarSeverity::Error, L"连接失败", err);
            }
        });
    }

    void MainWindow::OnNavSelectionChanged(NavigationView const&, NavigationViewSelectionChangedEventArgs const& args)
    {
        std::wstring tag = L"ports";
        if (args.IsSettingsSelected())
        {
            tag = L"settings";
        }
        else if (auto item = args.SelectedItem().try_as<NavigationViewItem>())
        {
            if (auto t = item.Tag().try_as<hstring>())
                tag = std::wstring(*t);
        }

        if (m_currentPage == L"connections" && tag != L"connections")
        {
            m_core.StopStream("connections");
        }
        m_currentPage = tag;

        PortsPanel().Visibility(tag == L"ports" ? Visibility::Visible : Visibility::Collapsed);
        ConnectionsPanel().Visibility(tag == L"connections" ? Visibility::Visible : Visibility::Collapsed);
        RulesPanel().Visibility(tag == L"rules" ? Visibility::Visible : Visibility::Collapsed);
        TunPanel().Visibility(tag == L"tun" ? Visibility::Visible : Visibility::Collapsed);
        BackupPanel().Visibility(tag == L"backup" ? Visibility::Visible : Visibility::Collapsed);
        LogsPanel().Visibility(tag == L"logs" ? Visibility::Visible : Visibility::Collapsed);
        SettingsPanel().Visibility(tag == L"settings" ? Visibility::Visible : Visibility::Collapsed);

        if (tag == L"ports")
        {
            PageHeaderTitle().Text(L"端口映射");
            PageHeaderSubtitle().Text(L"将 Clash 节点映射为独立本地代理端口 · 关闭窗口即彻底退出，已开启端口继续由 Clash 内核监听");
            LoadDashboardAndProxies();
        }
        else if (tag == L"connections")
        {
            PageHeaderTitle().Text(L"连接与流量");
            PageHeaderSubtitle().Text(L"实时查看 Mihomo 活跃连接与流量统计，支持按 PortPilot 端口筛选与断开连接");
            LoadConnections();
            m_core.StartStream("connections");
        }
        else if (tag == L"rules")
        {
            PageHeaderTitle().Text(L"规则查看");
            PageHeaderSubtitle().Text(L"查看当前 Clash Verge Rev 生效的分流规则与命中次数");
            LoadRules();
        }
        else if (tag == L"tun")
        {
            PageHeaderTitle().Text(L"TUN 兼容与诊断");
            PageHeaderSubtitle().Text(L"检测 Windows 下 TUN 模式与本地多端口代理的潜在冲突并提供托管修复");
            LoadTunDiagnostics();
        }
        else if (tag == L"backup")
        {
            PageHeaderTitle().Text(L"备份与回滚");
            PageHeaderSubtitle().Text(L"管理每次应用前自动生成的配置快照，支持一键回滚与彻底清理全部注入");
            LoadBackups();
        }
        else if (tag == L"logs")
        {
            PageHeaderTitle().Text(L"运行记录与日志");
            PageHeaderSubtitle().Text(L"查看端口操作历史、PortPilot 应用滚动日志以及 Mihomo 内核实时日志流");
            LoadHistory();
            LoadAppLogs();
        }
        else if (tag == L"settings")
        {
            PageHeaderTitle().Text(L"设置");
            PageHeaderSubtitle().Text(L"配置 Clash Verge Rev 数据路径、控制通道、测速参数与便携数据目录");
            LoadSettings();
        }
    }

    // ==================== 1. PORTS PAGE ====================

    void MainWindow::LoadDashboardAndProxies()
    {
        SetBusy(true);
        auto dq = this->DispatcherQueue();
        m_core.InvokeAsync(dq, "list_proxies", "{}", [this, dq](bool ok, IJsonValue data, std::wstring) {
            if (ok && data && data.ValueType() == JsonValueType::Array)
            {
                m_selectableNodes.clear();
                auto arr = data.GetArray();
                for (uint32_t i = 0; i < arr.Size(); ++i)
                {
                    auto p = arr.GetObjectAt(i);
                    bool isGroup = JsonBool(p, L"is_group", false);
                    auto name = JsonStr(p, L"name");
                    if (!isGroup && !name.empty() && name != L"DIRECT" && name != L"REJECT")
                    {
                        m_selectableNodes.push_back(name);
                    }
                }
            }

            m_core.InvokeAsync(dq, "get_dashboard", "{}", [this](bool ok2, IJsonValue data2, std::wstring err2) {
                SetBusy(false);
                if (!ok2 || !data2 || data2.ValueType() != JsonValueType::Object)
                {
                    ShowInfo(InfoBarSeverity::Error, L"获取状态失败", err2);
                    return;
                }
                auto dash = data2.GetObject();
                auto core = dash.GetNamedObject(L"core");
                bool connected = JsonBool(core, L"connected", false);
                std::wstring ver = JsonStr(core, L"mihomo_version", L"未连接");
                std::wstring mode = JsonStr(core, L"clash_verge_mode", L"");
                bool tun = JsonBool(core, L"tun_enabled", false);
                m_dataDir = JsonStr(core, L"data_dir");

                if (connected)
                {
                    CoreStatusText().Text(L"Mihomo " + ver + L" · " + mode);
                    CoreStatusDot().Fill(ThemeBrush(L"SystemFillColorSuccessBrush"));
                    CoreStatusPill().Background(ThemeBrush(L"SystemFillColorSuccessBackgroundBrush"));
                    if (tun)
                    {
                        TunBadgePill().Visibility(Visibility::Visible);
                        TunBadgeText().Text(L"TUN");
                        TunBadgePill().Background(ThemeBrush(L"SystemFillColorAttentionBackgroundBrush"));
                    }
                    else
                    {
                        TunBadgePill().Visibility(Visibility::Collapsed);
                    }
                }
                else
                {
                    CoreStatusText().Text(L"未连接内核");
                    CoreStatusDot().Fill(ThemeBrush(L"SystemFillColorCriticalBrush"));
                    CoreStatusPill().Background(ThemeBrush(L"SystemFillColorCriticalBackgroundBrush"));
                    TunBadgePill().Visibility(Visibility::Collapsed);
                }

                StatEnabledPorts().Text(std::to_wstring((int)JsonNum(dash, L"enabled_count")));
                StatListeningPorts().Text(std::to_wstring((int)JsonNum(dash, L"listening_count")));
                StatProxyCount().Text(std::to_wstring((int)JsonNum(dash, L"proxy_count")));
                StatDriftCount().Text(std::to_wstring((int)JsonNum(dash, L"drift_count")));

                m_cachedPorts = dash.GetNamedArray(L"ports");
                RenderPortsList();
            });
        });
    }

    void MainWindow::RenderPortsList()
    {
        auto panel = PortsListPanel();
        panel.Children().Clear();

        if (!m_cachedPorts || m_cachedPorts.Size() == 0)
        {
            Border emptyCard;
            emptyCard.CornerRadius({ 8, 8, 8, 8 });
            emptyCard.Padding({ 24, 28, 24, 28 });
            emptyCard.BorderThickness({ 1, 1, 1, 1 });
            emptyCard.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
            emptyCard.BorderBrush(ThemeBrush(L"CardStrokeColorDefaultBrush"));
            StackPanel sp;
            sp.Spacing(6);
            TextBlock t1;
            t1.Text(L"尚未配置任何本地代理端口");
            t1.FontSize(16);
            t1.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
            TextBlock t2;
            t2.Text(L"点击上方「新建端口」或「批量创建」，即可将 Clash 节点映射为独立的本地 HTTP / SOCKS5 / Mixed 代理端口。");
            t2.TextWrapping(TextWrapping::Wrap);
            t2.Foreground(ThemeBrush(L"TextFillColorSecondaryBrush"));
            sp.Children().Append(t1);
            sp.Children().Append(t2);
            emptyCard.Child(sp);
            panel.Children().Append(emptyCard);
            return;
        }

        m_suppressPortEvents = true;
        for (uint32_t i = 0; i < m_cachedPorts.Size(); ++i)
        {
            auto item = m_cachedPorts.GetObjectAt(i);
            auto mapping = item.GetNamedObject(L"mapping");
            auto runtime = item.GetNamedObject(L"runtime");

            std::wstring id = JsonStr(mapping, L"id");
            std::wstring name = JsonStr(mapping, L"name");
            int port = (int)JsonNum(mapping, L"port");
            std::wstring protocol = JsonStr(mapping, L"protocol", L"mixed");
            std::wstring listen = JsonStr(mapping, L"listen", L"127.0.0.1");
            bool enabled = JsonBool(mapping, L"enabled", false);
            std::wstring routeMode = JsonStr(mapping, L"route_mode", L"fixed_node");
            std::wstring selectedNode = JsonStr(mapping, L"selected_node", L"DIRECT");
            bool hasDelay = mapping.HasKey(L"last_delay_ms") && mapping.Lookup(L"last_delay_ms").ValueType() == JsonValueType::Number;
            int delayMs = hasDelay ? (int)JsonNum(mapping, L"last_delay_ms") : -1;

            std::wstring statusLabel = JsonStr(runtime, L"status_label", L"未知");
            bool ownedByMihomo = JsonBool(runtime, L"owned_by_mihomo", false);
            bool hasConflict = runtime.HasKey(L"conflict_pid") && runtime.Lookup(L"conflict_pid").ValueType() == JsonValueType::Number;

            Border card;
            card.CornerRadius({ 8, 8, 8, 8 });
            card.Padding({ 14, 12, 14, 12 });
            card.BorderThickness({ 1, 1, 1, 1 });
            card.BorderBrush(ThemeBrush(L"CardStrokeColorDefaultBrush"));
            card.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));

            StackPanel cardRoot;
            cardRoot.Spacing(10);

            // Row 1: ToggleSwitch + Address & Status Badges + Action Buttons
            Grid topRow;
            ColumnDefinition tc0, tc1, tc2;
            tc0.Width(GridLengthHelper::Auto());
            tc1.Width(GridLengthHelper::FromValueAndType(1, GridUnitType::Star));
            tc2.Width(GridLengthHelper::Auto());
            topRow.ColumnDefinitions().Append(tc0);
            topRow.ColumnDefinitions().Append(tc1);
            topRow.ColumnDefinitions().Append(tc2);
            topRow.ColumnSpacing(12);

            // Col 0: ToggleSwitch
            ToggleSwitch sw;
            sw.OnContent(box_value(L""));
            sw.OffContent(box_value(L""));
            sw.MinWidth(44);
            sw.IsOn(enabled);
            sw.VerticalAlignment(VerticalAlignment::Center);
            sw.Toggled([this, id](IInspectable const& sender, RoutedEventArgs const&) {
                if (m_suppressPortEvents) return;
                auto ts = sender.as<ToggleSwitch>();
                bool nextOn = ts.IsOn();
                JsonObject req;
                req.Insert(L"id", JsonValue::CreateStringValue(id));
                req.Insert(L"enabled", JsonValue::CreateBooleanValue(nextOn));
                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "toggle_port", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this](bool ok, IJsonValue, std::wstring err) {
                        SetBusy(false);
                        if (!ok) ShowInfo(InfoBarSeverity::Error, L"切换端口状态失败", err);
                        LoadDashboardAndProxies();
                    });
            });
            Grid::SetColumn(sw, 0);
            topRow.Children().Append(sw);

            // Col 1: Port address + protocol/status/delay badges
            StackPanel topLine;
            topLine.Orientation(Orientation::Horizontal);
            topLine.Spacing(8);
            topLine.VerticalAlignment(VerticalAlignment::Center);

            TextBlock portTb;
            portTb.Text(listen + L":" + std::to_wstring(port));
            portTb.FontSize(15);
            portTb.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
            portTb.VerticalAlignment(VerticalAlignment::Center);
            topLine.Children().Append(portTb);

            Border protoBadge;
            protoBadge.CornerRadius({ 4, 4, 4, 4 });
            protoBadge.Padding({ 6, 2, 6, 2 });
            protoBadge.VerticalAlignment(VerticalAlignment::Center);
            protoBadge.Background(ThemeBrush(L"SubtleFillColorSecondaryBrush"));
            TextBlock protoTb;
            std::wstring protoUpper = protocol;
            std::transform(protoUpper.begin(), protoUpper.end(), protoUpper.begin(), towupper);
            protoTb.Text(protoUpper);
            protoTb.FontSize(11);
            protoBadge.Child(protoTb);
            topLine.Children().Append(protoBadge);

            Border statusBadge;
            statusBadge.CornerRadius({ 4, 4, 4, 4 });
            statusBadge.Padding({ 6, 2, 6, 2 });
            statusBadge.VerticalAlignment(VerticalAlignment::Center);
            if (hasConflict)
                statusBadge.Background(ThemeBrush(L"SystemFillColorCriticalBackgroundBrush"));
            else if (enabled && ownedByMihomo)
                statusBadge.Background(ThemeBrush(L"SystemFillColorSuccessBackgroundBrush"));
            else
                statusBadge.Background(ThemeBrush(L"SubtleFillColorSecondaryBrush"));
            TextBlock statusTb;
            statusTb.Text(statusLabel);
            statusTb.FontSize(11);
            statusBadge.Child(statusTb);
            topLine.Children().Append(statusBadge);

            if (delayMs >= 0)
            {
                Border delayBadge;
                delayBadge.CornerRadius({ 4, 4, 4, 4 });
                delayBadge.Padding({ 6, 2, 6, 2 });
                delayBadge.VerticalAlignment(VerticalAlignment::Center);
                delayBadge.Background(delayMs < 200 ? ThemeBrush(L"SystemFillColorSuccessBackgroundBrush")
                    : (delayMs < 500 ? ThemeBrush(L"SystemFillColorCautionBackgroundBrush") : ThemeBrush(L"SystemFillColorCriticalBackgroundBrush")));
                TextBlock delayTb;
                delayTb.Text(std::to_wstring(delayMs) + L" ms");
                delayTb.FontSize(11);
                delayBadge.Child(delayTb);
                topLine.Children().Append(delayBadge);
            }

            Grid::SetColumn(topLine, 1);
            topRow.Children().Append(topLine);

            // Col 2: Action buttons
            StackPanel actions;
            actions.Orientation(Orientation::Horizontal);
            actions.Spacing(6);
            actions.VerticalAlignment(VerticalAlignment::Center);

            Button testBtn;
            testBtn.Content(box_value(L"测速"));
            testBtn.Padding({ 10, 5, 10, 5 });
            testBtn.Click([this, id](IInspectable const&, RoutedEventArgs const&) {
                JsonObject req;
                req.Insert(L"id", JsonValue::CreateStringValue(id));
                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "test_port_node", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this](bool ok, IJsonValue data, std::wstring err) {
                        SetBusy(false);
                        if (ok && data && data.ValueType() == JsonValueType::Object)
                        {
                            auto o = data.GetObject();
                            bool succ = JsonBool(o, L"success", false);
                            std::wstring target = JsonStr(o, L"target");
                            if (succ)
                                ShowInfo(InfoBarSeverity::Success, L"节点测速完成", target + L" 延迟: " + std::to_wstring((int)JsonNum(o, L"delay_ms")) + L" ms");
                            else
                                ShowInfo(InfoBarSeverity::Warning, L"节点测速失败", target + L": " + JsonStr(o, L"error"));
                        }
                        else
                        {
                            ShowInfo(InfoBarSeverity::Error, L"测速出错", err);
                        }
                        LoadDashboardAndProxies();
                    });
            });
            actions.Children().Append(testBtn);

            Button e2eBtn;
            e2eBtn.Content(box_value(L"端到端"));
            e2eBtn.Padding({ 10, 5, 10, 5 });
            e2eBtn.Click([this, id](IInspectable const&, RoutedEventArgs const&) {
                JsonObject req;
                req.Insert(L"id", JsonValue::CreateStringValue(id));
                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "test_port_e2e", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this](bool ok, IJsonValue data, std::wstring err) {
                        SetBusy(false);
                        if (ok && data && data.ValueType() == JsonValueType::Object)
                        {
                            auto o = data.GetObject();
                            bool reach = JsonBool(o, L"reachable", false);
                            int p = (int)JsonNum(o, L"port");
                            if (reach)
                                ShowInfo(InfoBarSeverity::Success, L"端口端到端连通", L"经由 127.0.0.1:" + std::to_wstring(p) + L" 访问成功 (" + std::to_wstring((int)JsonNum(o, L"delay_ms")) + L" ms, HTTP " + std::to_wstring((int)JsonNum(o, L"http_status")) + L")");
                            else
                                ShowInfo(InfoBarSeverity::Error, L"端口端到端不可达", L"127.0.0.1:" + std::to_wstring(p) + L" -> " + JsonStr(o, L"error"));
                        }
                        else
                        {
                            ShowInfo(InfoBarSeverity::Error, L"检测出错", err);
                        }
                        LoadDashboardAndProxies();
                    });
            });
            actions.Children().Append(e2eBtn);

            Button copyBtn;
            copyBtn.Content(box_value(L"复制"));
            copyBtn.Padding({ 10, 5, 10, 5 });
            copyBtn.Click([this, protocol, listen, port](IInspectable const&, RoutedEventArgs const&) {
                std::wstring host = (listen == L"0.0.0.0" || listen == L"::") ? L"127.0.0.1" : listen;
                std::wstring scheme = (protocol == L"socks") ? L"socks5://" : L"http://";
                std::wstring url = scheme + host + L":" + std::to_wstring(port);
                CopyToClipboard(url);
                ShowInfo(InfoBarSeverity::Informational, L"已复制代理地址", url);
            });
            actions.Children().Append(copyBtn);

            Button editBtn;
            editBtn.Content(box_value(L"编辑"));
            editBtn.Padding({ 10, 5, 10, 5 });
            editBtn.Click([this, mapping](IInspectable const&, RoutedEventArgs const&) {
                OpenPortEditorDialog(mapping);
            });
            actions.Children().Append(editBtn);

            Button delBtn;
            delBtn.Content(box_value(L"删除"));
            delBtn.Padding({ 10, 5, 10, 5 });
            delBtn.Click([this, id, port](IInspectable const&, RoutedEventArgs const&) {
                JsonObject req;
                req.Insert(L"id", JsonValue::CreateStringValue(id));
                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "delete_port", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this, port](bool ok, IJsonValue, std::wstring err) {
                        SetBusy(false);
                        if (ok) ShowInfo(InfoBarSeverity::Success, L"已删除端口", L"端口 " + std::to_wstring(port) + L" 已删除并同步。");
                        else ShowInfo(InfoBarSeverity::Error, L"删除失败", err);
                        LoadDashboardAndProxies();
                    });
            });
            actions.Children().Append(delBtn);

            Grid::SetColumn(actions, 2);
            topRow.Children().Append(actions);
            cardRoot.Children().Append(topRow);

            // Row 2: Wide Node Selector + Remark / Route Mode
            Grid bottomRow;
            ColumnDefinition bc0, bc1;
            bc0.Width(GridLengthHelper::Auto());
            bc1.Width(GridLengthHelper::FromValueAndType(1, GridUnitType::Star));
            bottomRow.ColumnDefinitions().Append(bc0);
            bottomRow.ColumnDefinitions().Append(bc1);
            bottomRow.ColumnSpacing(12);
            bottomRow.Margin({ 56, 0, 0, 0 });

            ComboBox nodeCombo;
            nodeCombo.Width(320);
            nodeCombo.VerticalAlignment(VerticalAlignment::Center);

            ComboBoxItem ruleOpt;
            ruleOpt.Content(box_value(L"[跟随 Clash 分流规则]"));
            ruleOpt.Tag(box_value(L"__FOLLOW_RULES__"));
            nodeCombo.Items().Append(ruleOpt);

            ComboBoxItem directOpt;
            directOpt.Content(box_value(L"DIRECT"));
            directOpt.Tag(box_value(L"DIRECT"));
            nodeCombo.Items().Append(directOpt);

            ComboBoxItem rejectOpt;
            rejectOpt.Content(box_value(L"REJECT"));
            rejectOpt.Tag(box_value(L"REJECT"));
            nodeCombo.Items().Append(rejectOpt);

            int selectedIdx = (routeMode == L"follow_rules") ? 0 : (selectedNode == L"DIRECT" ? 1 : (selectedNode == L"REJECT" ? 2 : -1));
            int curIdx = 3;
            for (auto const& n : m_selectableNodes)
            {
                ComboBoxItem ci;
                ci.Content(box_value(n));
                ci.Tag(box_value(n));
                nodeCombo.Items().Append(ci);
                if (routeMode == L"fixed_node" && n == selectedNode)
                    selectedIdx = curIdx;
                ++curIdx;
            }
            if (selectedIdx < 0 && !selectedNode.empty())
            {
                ComboBoxItem missingCi;
                missingCi.Content(box_value(selectedNode + L" (已失效)"));
                missingCi.Tag(box_value(selectedNode));
                nodeCombo.Items().Append(missingCi);
                selectedIdx = curIdx;
            }
            if (selectedIdx >= 0) nodeCombo.SelectedIndex(selectedIdx);

            nodeCombo.SelectionChanged([this, id](IInspectable const& sender, SelectionChangedEventArgs const&) {
                if (m_suppressPortEvents) return;
                auto cb = sender.as<ComboBox>();
                if (auto ci = cb.SelectedItem().try_as<ComboBoxItem>())
                {
                    if (auto tag = ci.Tag().try_as<hstring>())
                    {
                        std::wstring val(*tag);
                        JsonObject req;
                        req.Insert(L"id", JsonValue::CreateStringValue(id));
                        if (val == L"__FOLLOW_RULES__")
                        {
                            req.Insert(L"node", JsonValue::CreateStringValue(L"DIRECT"));
                            req.Insert(L"route_mode", JsonValue::CreateStringValue(L"follow_rules"));
                        }
                        else
                        {
                            req.Insert(L"node", JsonValue::CreateStringValue(val));
                            req.Insert(L"route_mode", JsonValue::CreateStringValue(L"fixed_node"));
                        }
                        SetBusy(true);
                        m_core.InvokeAsync(this->DispatcherQueue(), "select_port_node", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                            [this, val](bool ok, IJsonValue, std::wstring err) {
                                SetBusy(false);
                                if (ok)
                                    ShowInfo(InfoBarSeverity::Success, L"节点已切换", L"已即时切换至 " + val);
                                else
                                    ShowInfo(InfoBarSeverity::Error, L"切换节点失败", err);
                                LoadDashboardAndProxies();
                            });
                    }
                }
            });
            Grid::SetColumn(nodeCombo, 0);
            bottomRow.Children().Append(nodeCombo);

            TextBlock subTb;
            subTb.Text(name + (routeMode == L"follow_rules" ? L"  ·  跟随分流规则" : L"  ·  固定节点"));
            subTb.FontSize(12);
            subTb.Foreground(ThemeBrush(L"TextFillColorSecondaryBrush"));
            subTb.VerticalAlignment(VerticalAlignment::Center);
            subTb.TextWrapping(TextWrapping::Wrap);
            Grid::SetColumn(subTb, 1);
            bottomRow.Children().Append(subTb);

            cardRoot.Children().Append(bottomRow);
            card.Child(cardRoot);
            panel.Children().Append(card);
        }
        m_suppressPortEvents = false;
    }

    void MainWindow::OpenPortEditorDialog(JsonObject existingMapping)
    {
        auto showDialog = [this, existingMapping](int suggestedPort) {
            bool isEdit = existingMapping != nullptr;
            ContentDialog dlg;
            dlg.XamlRoot(this->Content().XamlRoot());
            dlg.Title(box_value(isEdit ? L"编辑代理端口" : L"新建代理端口"));
            dlg.PrimaryButtonText(L"保存并应用");
            dlg.CloseButtonText(L"取消");
            dlg.DefaultButton(ContentDialogButton::Primary);

            StackPanel sp;
            sp.Spacing(10);
            sp.MinWidth(420);

            TextBox portBox;
            portBox.Header(box_value(L"本地端口号 (1024-65535)"));
            portBox.Text(std::to_wstring(isEdit ? (int)JsonNum(existingMapping, L"port") : suggestedPort));
            sp.Children().Append(portBox);

            TextBox nameBox;
            nameBox.Header(box_value(L"备注名称"));
            nameBox.Text(isEdit ? JsonStr(existingMapping, L"name") : (L"端口 " + std::to_wstring(suggestedPort)));
            sp.Children().Append(nameBox);

            ComboBox protoCombo;
            protoCombo.Header(box_value(L"代理协议"));
            protoCombo.HorizontalAlignment(HorizontalAlignment::Stretch);
            for (auto const& p : { std::pair{L"Mixed (HTTP + SOCKS5)", L"mixed"}, std::pair{L"HTTP", L"http"}, std::pair{L"SOCKS5", L"socks"} })
            {
                ComboBoxItem ci;
                ci.Content(box_value(p.first));
                ci.Tag(box_value(p.second));
                protoCombo.Items().Append(ci);
            }
            std::wstring curProto = isEdit ? JsonStr(existingMapping, L"protocol", L"mixed") : L"mixed";
            protoCombo.SelectedIndex(curProto == L"http" ? 1 : (curProto == L"socks" ? 2 : 0));
            sp.Children().Append(protoCombo);

            ComboBox listenCombo;
            listenCombo.Header(box_value(L"监听地址"));
            listenCombo.HorizontalAlignment(HorizontalAlignment::Stretch);
            ComboBoxItem l1; l1.Content(box_value(L"仅本机 (127.0.0.1)")); l1.Tag(box_value(L"127.0.0.1"));
            ComboBoxItem l2; l2.Content(box_value(L"局域网共享 (0.0.0.0)")); l2.Tag(box_value(L"0.0.0.0"));
            listenCombo.Items().Append(l1);
            listenCombo.Items().Append(l2);
            listenCombo.SelectedIndex((isEdit && JsonStr(existingMapping, L"listen") == L"0.0.0.0") ? 1 : 0);
            sp.Children().Append(listenCombo);

            ComboBox nodeCombo;
            nodeCombo.Header(box_value(L"目标节点 / 路由模式"));
            nodeCombo.HorizontalAlignment(HorizontalAlignment::Stretch);
            ComboBoxItem r0; r0.Content(box_value(L"[跟随 Clash 分流规则]")); r0.Tag(box_value(L"__FOLLOW_RULES__"));
            ComboBoxItem r1; r1.Content(box_value(L"DIRECT")); r1.Tag(box_value(L"DIRECT"));
            nodeCombo.Items().Append(r0);
            nodeCombo.Items().Append(r1);
            std::wstring curNode = isEdit ? JsonStr(existingMapping, L"selected_node") : (m_selectableNodes.empty() ? L"DIRECT" : m_selectableNodes[0]);
            std::wstring curMode = isEdit ? JsonStr(existingMapping, L"route_mode", L"fixed_node") : L"fixed_node";
            int selIdx = (curMode == L"follow_rules") ? 0 : (curNode == L"DIRECT" ? 1 : 2);
            int idx = 2;
            for (auto const& n : m_selectableNodes)
            {
                ComboBoxItem ci;
                ci.Content(box_value(n));
                ci.Tag(box_value(n));
                nodeCombo.Items().Append(ci);
                if (curMode == L"fixed_node" && n == curNode) selIdx = idx;
                ++idx;
            }
            nodeCombo.SelectedIndex(selIdx < (int)nodeCombo.Items().Size() ? selIdx : 1);
            sp.Children().Append(nodeCombo);

            ToggleSwitch udpSw;
            udpSw.Header(box_value(L"启用 UDP 转发 (Mixed / SOCKS5)"));
            udpSw.IsOn(isEdit ? JsonBool(existingMapping, L"udp", true) : true);
            sp.Children().Append(udpSw);

            TextBox userBox;
            userBox.Header(box_value(L"鉴权用户名（可选）"));
            userBox.Text(isEdit ? JsonStr(existingMapping, L"auth_username") : L"");
            sp.Children().Append(userBox);

            TextBox passBox;
            passBox.Header(box_value(L"鉴权密码（可选）"));
            passBox.Text(isEdit ? JsonStr(existingMapping, L"auth_password") : L"");
            sp.Children().Append(passBox);

            ScrollViewer sv;
            sv.Content(sp);
            sv.MaxHeight(520);
            dlg.Content(sv);

            dlg.PrimaryButtonClick([this, existingMapping, isEdit, portBox, nameBox, protoCombo, listenCombo, nodeCombo, udpSw, userBox, passBox](ContentDialog const&, ContentDialogButtonClickEventArgs const&) {
                int p = _wtoi(portBox.Text().c_str());
                if (p < 1024 || p > 65535)
                {
                    ShowInfo(InfoBarSeverity::Error, L"端口无效", L"请输入 1024 ~ 65535 之间的端口号。");
                    return;
                }
                std::wstring proto = std::wstring(protoCombo.SelectedItem().as<ComboBoxItem>().Tag().as<hstring>());
                std::wstring listen = std::wstring(listenCombo.SelectedItem().as<ComboBoxItem>().Tag().as<hstring>());
                std::wstring nodeTag = std::wstring(nodeCombo.SelectedItem().as<ComboBoxItem>().Tag().as<hstring>());

                JsonObject m;
                m.Insert(L"id", JsonValue::CreateStringValue(isEdit ? JsonStr(existingMapping, L"id") : L""));
                m.Insert(L"name", JsonValue::CreateStringValue(nameBox.Text()));
                m.Insert(L"port", JsonValue::CreateNumberValue(p));
                m.Insert(L"protocol", JsonValue::CreateStringValue(proto));
                m.Insert(L"listen", JsonValue::CreateStringValue(listen));
                m.Insert(L"enabled", JsonValue::CreateBooleanValue(isEdit ? JsonBool(existingMapping, L"enabled", true) : true));
                m.Insert(L"route_mode", JsonValue::CreateStringValue(nodeTag == L"__FOLLOW_RULES__" ? L"follow_rules" : L"fixed_node"));
                m.Insert(L"selected_node", JsonValue::CreateStringValue(nodeTag == L"__FOLLOW_RULES__" ? L"DIRECT" : nodeTag));
                m.Insert(L"udp", JsonValue::CreateBooleanValue(udpSw.IsOn()));
                if (!userBox.Text().empty() && !passBox.Text().empty())
                {
                    m.Insert(L"auth_username", JsonValue::CreateStringValue(userBox.Text()));
                    m.Insert(L"auth_password", JsonValue::CreateStringValue(passBox.Text()));
                }

                JsonObject req;
                req.Insert(L"apply_now", JsonValue::CreateBooleanValue(true));
                req.Insert(L"mapping", m);

                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "upsert_port", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this, p](bool ok, IJsonValue, std::wstring err) {
                        SetBusy(false);
                        if (ok) ShowInfo(InfoBarSeverity::Success, L"端口已保存并生效", L"端口 :" + std::to_wstring(p) + L" 已写入并同步至 Clash 内核。");
                        else ShowInfo(InfoBarSeverity::Error, L"保存失败", err);
                        LoadDashboardAndProxies();
                    });
            });

            dlg.ShowAsync();
        };

        if (existingMapping != nullptr)
        {
            showDialog((int)JsonNum(existingMapping, L"port", 10001));
        }
        else
        {
            m_core.InvokeAsync(this->DispatcherQueue(), "next_available_port", "{}", [showDialog](bool ok, IJsonValue data, std::wstring) {
                int port = 10001;
                if (ok && data && data.ValueType() == JsonValueType::Object)
                    port = (int)JsonNum(data.GetObject(), L"port", 10001);
                showDialog(port);
            });
        }
    }

    void MainWindow::OnAddPortClick(IInspectable const&, RoutedEventArgs const&)
    {
        OpenPortEditorDialog(nullptr);
    }

    void MainWindow::OnBatchCreateClick(IInspectable const&, RoutedEventArgs const&)
    {
        m_core.InvokeAsync(this->DispatcherQueue(), "next_available_port", "{}", [this](bool ok, IJsonValue data, std::wstring) {
            int startPort = (ok && data && data.ValueType() == JsonValueType::Object)
                ? (int)JsonNum(data.GetObject(), L"port", 10001) : 10001;

            ContentDialog dlg;
            dlg.XamlRoot(this->Content().XamlRoot());
            dlg.Title(box_value(L"批量创建本地代理端口"));
            dlg.PrimaryButtonText(L"批量创建并生效");
            dlg.CloseButtonText(L"取消");
            dlg.DefaultButton(ContentDialogButton::Primary);

            StackPanel sp;
            sp.Spacing(10);
            sp.MinWidth(380);

            TextBox startBox;
            startBox.Header(box_value(L"起始端口号（自动跳过已占用端口）"));
            startBox.Text(std::to_wstring(startPort));
            sp.Children().Append(startBox);

            TextBox countBox;
            countBox.Header(box_value(L"创建数量 (1 ~ 50)"));
            countBox.Text(L"5");
            sp.Children().Append(countBox);

            ComboBox protoCombo;
            protoCombo.Header(box_value(L"协议"));
            protoCombo.HorizontalAlignment(HorizontalAlignment::Stretch);
            ComboBoxItem p1; p1.Content(box_value(L"Mixed (HTTP + SOCKS5)")); p1.Tag(box_value(L"mixed"));
            ComboBoxItem p2; p2.Content(box_value(L"HTTP")); p2.Tag(box_value(L"http"));
            ComboBoxItem p3; p3.Content(box_value(L"SOCKS5")); p3.Tag(box_value(L"socks"));
            protoCombo.Items().Append(p1); protoCombo.Items().Append(p2); protoCombo.Items().Append(p3);
            protoCombo.SelectedIndex(0);
            sp.Children().Append(protoCombo);

            TextBlock hint;
            hint.Text(L"将按顺序为每个新建端口分配当前订阅中的可用节点，创建后可随时单独调整。");
            hint.FontSize(12);
            hint.Opacity(0.75);
            hint.TextWrapping(TextWrapping::Wrap);
            sp.Children().Append(hint);

            dlg.Content(sp);
            dlg.PrimaryButtonClick([this, startBox, countBox, protoCombo](ContentDialog const&, ContentDialogButtonClickEventArgs const&) {
                int spPort = _wtoi(startBox.Text().c_str());
                int cnt = _wtoi(countBox.Text().c_str());
                std::wstring proto = std::wstring(protoCombo.SelectedItem().as<ComboBoxItem>().Tag().as<hstring>());

                JsonObject req;
                req.Insert(L"start_port", JsonValue::CreateNumberValue(spPort));
                req.Insert(L"count", JsonValue::CreateNumberValue(cnt));
                req.Insert(L"protocol", JsonValue::CreateStringValue(proto));
                req.Insert(L"listen", JsonValue::CreateStringValue(L"127.0.0.1"));
                req.Insert(L"enabled", JsonValue::CreateBooleanValue(true));
                JsonArray nodesArr;
                for (auto const& n : m_selectableNodes) nodesArr.Append(JsonValue::CreateStringValue(n));
                req.Insert(L"nodes", nodesArr);

                SetBusy(true);
                m_core.InvokeAsync(this->DispatcherQueue(), "batch_create_ports", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this](bool ok2, IJsonValue, std::wstring err) {
                        SetBusy(false);
                        if (ok2) ShowInfo(InfoBarSeverity::Success, L"批量创建成功", L"端口已全部创建并同步生效。");
                        else ShowInfo(InfoBarSeverity::Error, L"批量创建失败", err);
                        LoadDashboardAndProxies();
                    });
            });
            dlg.ShowAsync();
        });
    }

    void MainWindow::OnTestAllNodesClick(IInspectable const&, RoutedEventArgs const&)
    {
        SetBusy(true);
        ShowInfo(InfoBarSeverity::Informational, L"正在并发测速", L"正在测试所有 Clash 节点延迟，请稍候...");
        m_core.InvokeAsync(this->DispatcherQueue(), "test_all_nodes", "{}", [this](bool ok, IJsonValue data, std::wstring err) {
            SetBusy(false);
            if (ok && data && data.ValueType() == JsonValueType::Array)
            {
                auto arr = data.GetArray();
                int okCnt = 0;
                for (uint32_t i = 0; i < arr.Size(); ++i)
                    if (JsonBool(arr.GetObjectAt(i), L"success", false)) ++okCnt;
                ShowInfo(InfoBarSeverity::Success, L"全部节点测速完成", L"可用节点: " + std::to_wstring(okCnt) + L" / " + std::to_wstring(arr.Size()));
            }
            else
            {
                ShowInfo(InfoBarSeverity::Error, L"批量测速失败", err);
            }
            LoadDashboardAndProxies();
        });
    }

    void MainWindow::OnApplyAllClick(IInspectable const&, RoutedEventArgs const&)
    {
        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "apply_all", R"({"reason":"手动同步应用"})",
            [this](bool ok, IJsonValue data, std::wstring err) {
                SetBusy(false);
                if (ok)
                {
                    int cnt = (data && data.ValueType() == JsonValueType::Object) ? (int)JsonNum(data.GetObject(), L"enabled_ports") : 0;
                    ShowInfo(InfoBarSeverity::Success, L"同步应用成功", L"已通过 verge-mihomo 预检并生效 " + std::to_wstring(cnt) + L" 个端口。");
                }
                else
                {
                    ShowInfo(InfoBarSeverity::Error, L"同步失败（已自动保护/回滚）", err);
                }
                LoadDashboardAndProxies();
            });
    }

    void MainWindow::OnRefreshDashboardClick(IInspectable const&, RoutedEventArgs const&)
    {
        LoadDashboardAndProxies();
    }

    // ==================== 2. CONNECTIONS PAGE ====================

    void MainWindow::LoadConnections()
    {
        // Populate filter combo
        auto combo = ConnFilterCombo();
        combo.Items().Clear();
        ComboBoxItem allItem; allItem.Content(box_value(L"全部连接")); allItem.Tag(box_value(L"all")); combo.Items().Append(allItem);
        ComboBoxItem ppItem; ppItem.Content(box_value(L"仅 PortPilot 端口")); ppItem.Tag(box_value(L"portpilot")); combo.Items().Append(ppItem);
        if (m_cachedPorts)
        {
            for (uint32_t i = 0; i < m_cachedPorts.Size(); ++i)
            {
                int p = (int)JsonNum(m_cachedPorts.GetObjectAt(i).GetNamedObject(L"mapping"), L"port");
                ComboBoxItem ci;
                ci.Content(box_value(L"端口 :" + std::to_wstring(p)));
                ci.Tag(box_value(std::to_wstring(p)));
                combo.Items().Append(ci);
            }
        }
        combo.SelectedIndex(0);

        m_core.InvokeAsync(this->DispatcherQueue(), "get_connections", "{}", [this](bool ok, IJsonValue data, std::wstring) {
            if (ok && data && data.ValueType() == JsonValueType::Object)
            {
                m_cachedConnections = data.GetObject();
                RenderConnectionsList();
            }
        });
    }

    void MainWindow::RenderConnectionsList()
    {
        if (!m_cachedConnections) return;
        uint64_t upTotal = (uint64_t)JsonNum(m_cachedConnections, L"uploadTotal");
        uint64_t downTotal = (uint64_t)JsonNum(m_cachedConnections, L"downloadTotal");
        ConnTotalTrafficText().Text(CoreBridge::FormatBytes(upTotal) + L" / " + CoreBridge::FormatBytes(downTotal));

        auto conns = m_cachedConnections.HasKey(L"connections") && m_cachedConnections.Lookup(L"connections").ValueType() == JsonValueType::Array
            ? m_cachedConnections.GetNamedArray(L"connections") : JsonArray();
        ConnActiveCountText().Text(std::to_wstring(conns.Size()));

        std::wstring filterTag = L"all";
        if (auto ci = ConnFilterCombo().SelectedItem().try_as<ComboBoxItem>())
            if (auto t = ci.Tag().try_as<hstring>()) filterTag = std::wstring(*t);
        std::wstring query = ToLower(std::wstring(ConnSearchBox().Text()));

        auto panel = ConnectionsListPanel();
        panel.Children().Clear();

        uint32_t shown = 0;
        for (uint32_t i = 0; i < conns.Size() && shown < 150; ++i)
        {
            auto c = conns.GetObjectAt(i);
            auto meta = c.GetNamedObject(L"metadata");
            std::wstring inbound = JsonStr(meta, L"inboundName");
            std::wstring inPort = JsonStr(meta, L"inboundPort");
            std::wstring host = JsonStr(meta, L"host");
            if (host.empty()) host = JsonStr(meta, L"destinationIP");
            std::wstring dstPort = JsonStr(meta, L"destinationPort");
            std::wstring proc = JsonStr(meta, L"process");
            std::wstring cid = JsonStr(c, L"id");

            if (filterTag == L"portpilot" && inbound.rfind(L"portpilot-", 0) != 0) continue;
            if (filterTag != L"all" && filterTag != L"portpilot" && inPort != filterTag && inbound != (L"portpilot-" + filterTag)) continue;

            std::wstring chainStr;
            if (c.HasKey(L"chains") && c.Lookup(L"chains").ValueType() == JsonValueType::Array)
            {
                auto ch = c.GetNamedArray(L"chains");
                for (uint32_t j = 0; j < ch.Size(); ++j)
                {
                    if (j > 0) chainStr += L" → ";
                    chainStr += std::wstring(ch.GetStringAt(j));
                }
            }

            if (!query.empty())
            {
                std::wstring hay = ToLower(host + L" " + proc + L" " + chainStr + L" " + inbound + L" " + inPort);
                if (hay.find(query) == std::wstring::npos) continue;
            }

            Border rowCard;
            rowCard.CornerRadius({ 6, 6, 6, 6 });
            rowCard.Padding({ 12, 8, 12, 8 });
            rowCard.BorderThickness({ 1, 1, 1, 1 });
            rowCard.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
            rowCard.BorderBrush(ThemeBrush(L"CardStrokeColorDefaultBrush"));

            Grid g;
            ColumnDefinition c0, c1, c2;
            c0.Width(GridLengthHelper::FromValueAndType(1, GridUnitType::Star));
            c1.Width(GridLengthHelper::Auto());
            c2.Width(GridLengthHelper::Auto());
            g.ColumnDefinitions().Append(c0); g.ColumnDefinitions().Append(c1); g.ColumnDefinitions().Append(c2);
            g.ColumnSpacing(12);

            StackPanel left;
            left.Spacing(2);
            TextBlock t1;
            t1.Text(host + L":" + dstPort + (proc.empty() ? L"" : (L"  (" + proc + L")")));
            t1.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
            TextBlock t2;
            t2.Text((inbound.empty() ? (L"入站:" + inPort) : inbound) + L"  ·  " + chainStr);
            t2.FontSize(12);
            t2.Opacity(0.75);
            left.Children().Append(t1); left.Children().Append(t2);
            Grid::SetColumn(left, 0); g.Children().Append(left);

            TextBlock trafficTb;
            trafficTb.Text(L"↑ " + CoreBridge::FormatBytes((uint64_t)JsonNum(c, L"upload")) + L"  ↓ " + CoreBridge::FormatBytes((uint64_t)JsonNum(c, L"download")));
            trafficTb.FontSize(12);
            trafficTb.VerticalAlignment(VerticalAlignment::Center);
            Grid::SetColumn(trafficTb, 1); g.Children().Append(trafficTb);

            Button closeBtn;
            closeBtn.Content(box_value(L"断开"));
            closeBtn.Click([this, cid](IInspectable const&, RoutedEventArgs const&) {
                JsonObject req;
                req.Insert(L"id", JsonValue::CreateStringValue(cid));
                m_core.InvokeAsync(this->DispatcherQueue(), "close_connection", CoreBridge::WideToUtf8(std::wstring(req.Stringify())), nullptr);
            });
            Grid::SetColumn(closeBtn, 2); g.Children().Append(closeBtn);

            rowCard.Child(g);
            panel.Children().Append(rowCard);
            ++shown;
        }
    }

    void MainWindow::OnConnFilterChanged(IInspectable const&, SelectionChangedEventArgs const&) { RenderConnectionsList(); }
    void MainWindow::OnConnSearchChanged(IInspectable const&, TextChangedEventArgs const&) { RenderConnectionsList(); }
    void MainWindow::OnRefreshConnectionsClick(IInspectable const&, RoutedEventArgs const&) { LoadConnections(); }

    void MainWindow::OnCloseFilteredConnsClick(IInspectable const&, RoutedEventArgs const&)
    {
        if (auto ci = ConnFilterCombo().SelectedItem().try_as<ComboBoxItem>())
        {
            std::wstring tag = std::wstring(ci.Tag().as<hstring>());
            int port = _wtoi(tag.c_str());
            if (port >= 1024)
            {
                JsonObject req;
                req.Insert(L"port", JsonValue::CreateNumberValue(port));
                m_core.InvokeAsync(this->DispatcherQueue(), "close_port_connections", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                    [this, port](bool ok, IJsonValue data, std::wstring err) {
                        if (ok) ShowInfo(InfoBarSeverity::Success, L"已断开连接", L"已断开端口 :" + std::to_wstring(port) + L" 的活跃连接。");
                        else ShowInfo(InfoBarSeverity::Error, L"断开失败", err);
                    });
                return;
            }
        }
        ShowInfo(InfoBarSeverity::Informational, L"提示", L"请在左侧下拉框中选择具体 PortPilot 端口后再批量断开该端口连接。");
    }

    // ==================== 3. RULES PAGE ====================

    void MainWindow::LoadRules()
    {
        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "get_rules", "{}", [this](bool ok, IJsonValue data, std::wstring err) {
            SetBusy(false);
            if (!ok || !data || data.ValueType() != JsonValueType::Array)
            {
                ShowInfo(InfoBarSeverity::Error, L"加载规则失败", err);
                return;
            }
            m_cachedRules = data.GetArray();

            auto combo = RuleTypeCombo();
            combo.Items().Clear();
            for (auto const& t : { L"全部类型", L"Domain", L"DomainSuffix", L"DomainKeyword", L"IPCIDR", L"ProcessName", L"GeoIP", L"Match" })
            {
                ComboBoxItem ci; ci.Content(box_value(t)); ci.Tag(box_value(t));
                combo.Items().Append(ci);
            }
            combo.SelectedIndex(0);
            RenderRulesList();
        });
    }

    void MainWindow::RenderRulesList()
    {
        auto panel = RulesListPanel();
        panel.Children().Clear();
        if (!m_cachedRules) return;

        std::wstring typeFilter = L"全部类型";
        if (auto ci = RuleTypeCombo().SelectedItem().try_as<ComboBoxItem>())
            typeFilter = std::wstring(ci.Tag().as<hstring>());
        std::wstring query = ToLower(std::wstring(RuleSearchBox().Text()));

        uint32_t matched = 0;
        for (uint32_t i = 0; i < m_cachedRules.Size(); ++i)
        {
            auto r = m_cachedRules.GetObjectAt(i);
            std::wstring rtype = JsonStr(r, L"rule_type");
            std::wstring payload = JsonStr(r, L"payload");
            std::wstring proxy = JsonStr(r, L"proxy");
            if (typeFilter != L"全部类型" && rtype != typeFilter) continue;
            if (!query.empty() && ToLower(rtype + L" " + payload + L" " + proxy).find(query) == std::wstring::npos) continue;
            ++matched;
            if (matched > 250) continue;

            Border row;
            row.CornerRadius({ 4, 4, 4, 4 });
            row.Padding({ 10, 6, 10, 6 });
            row.BorderThickness({ 1, 1, 1, 1 });
            row.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
            row.BorderBrush(ThemeBrush(L"CardStrokeColorDefaultBrush"));

            Grid g;
            ColumnDefinition c0, c1, c2, c3;
            c0.Width(GridLengthHelper::FromPixels(54));
            c1.Width(GridLengthHelper::FromPixels(130));
            c2.Width(GridLengthHelper::FromValueAndType(1, GridUnitType::Star));
            c3.Width(GridLengthHelper::Auto());
            g.ColumnDefinitions().Append(c0); g.ColumnDefinitions().Append(c1); g.ColumnDefinitions().Append(c2); g.ColumnDefinitions().Append(c3);
            g.ColumnSpacing(8);

            TextBlock idxTb; idxTb.Text(L"#" + std::to_wstring((int)JsonNum(r, L"index"))); idxTb.Opacity(0.6); idxTb.FontSize(12);
            Grid::SetColumn(idxTb, 0); g.Children().Append(idxTb);

            TextBlock typeTb; typeTb.Text(rtype); typeTb.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold()); typeTb.FontSize(12);
            Grid::SetColumn(typeTb, 1); g.Children().Append(typeTb);

            TextBlock payTb; payTb.Text(payload.empty() ? L"(全部匹配)" : payload); payTb.FontSize(12); payTb.IsTextSelectionEnabled(true);
            Grid::SetColumn(payTb, 2); g.Children().Append(payTb);

            TextBlock prxTb; prxTb.Text(proxy + L"  · 命中 " + std::to_wstring((uint64_t)JsonNum(r, L"hit_count"))); prxTb.FontSize(12); prxTb.Opacity(0.8);
            Grid::SetColumn(prxTb, 3); g.Children().Append(prxTb);

            row.Child(g);
            panel.Children().Append(row);
        }

        RulesCountText().Text(L"匹配 " + std::to_wstring(matched) + L" / 共 " + std::to_wstring(m_cachedRules.Size()) + L" 条规则" + (matched > 250 ? L"（仅显示前 250 条）" : L""));
    }

    void MainWindow::OnRuleFilterChanged(IInspectable const&, SelectionChangedEventArgs const&) { RenderRulesList(); }
    void MainWindow::OnRuleSearchChanged(IInspectable const&, TextChangedEventArgs const&) { RenderRulesList(); }
    void MainWindow::OnRefreshRulesClick(IInspectable const&, RoutedEventArgs const&) { LoadRules(); }

    // ==================== 4. TUN COMPAT PAGE ====================

    void MainWindow::LoadTunDiagnostics()
    {
        SetBusy(true);
        auto dq = this->DispatcherQueue();
        m_core.InvokeAsync(dq, "get_settings", "{}", [this](bool ok, IJsonValue data, std::wstring) {
            if (ok && data && data.ValueType() == JsonValueType::Object)
            {
                auto tun = data.GetObject().GetNamedObject(L"tun_compat");
                TunAutoDetectSwitch().IsOn(JsonBool(tun, L"ensure_auto_detect_interface", true));
                TunSnifferSwitch().IsOn(JsonBool(tun, L"ensure_sniffer_for_fake_ip", true));
                TunRelaxStrictSwitch().IsOn(JsonBool(tun, L"relax_strict_route_for_lan", false));
                std::wstring cidrs;
                if (tun.HasKey(L"route_exclude_addresses") && tun.Lookup(L"route_exclude_addresses").ValueType() == JsonValueType::Array)
                {
                    auto arr = tun.GetNamedArray(L"route_exclude_addresses");
                    for (uint32_t i = 0; i < arr.Size(); ++i)
                    {
                        if (i > 0) cidrs += L", ";
                        cidrs += std::wstring(arr.GetStringAt(i));
                    }
                }
                TunExcludeCidrBox().Text(cidrs);
            }
        });

        m_core.InvokeAsync(dq, "get_tun_diagnostics", "{}", [this](bool ok, IJsonValue data, std::wstring err) {
            SetBusy(false);
            if (!ok || !data || data.ValueType() != JsonValueType::Object)
            {
                TunSummaryText().Text(L"无法获取 TUN 诊断：" + err);
                return;
            }
            auto d = data.GetObject();
            std::wostringstream oss;
            oss << L"TUN 状态: " << (JsonBool(d, L"tun_enabled") ? L"已开启" : L"未开启")
                << L"  |  Stack: " << JsonStr(d, L"stack")
                << L"  |  AutoRoute: " << (JsonBool(d, L"auto_route") ? L"开" : L"关")
                << L"  |  StrictRoute: " << (JsonBool(d, L"strict_route") ? L"开" : L"关")
                << L"  |  AutoDetectInterface: " << (JsonBool(d, L"auto_detect_interface") ? L"开" : L"关")
                << L"  |  DNS模式: " << JsonStr(d, L"dns_enhanced_mode")
                << L"  |  Sniffer: " << (JsonBool(d, L"sniffer_enabled") ? L"开" : L"关")
                << L"  |  服务管道: " << (JsonBool(d, L"service_pipe_active") ? L"已连接" : L"否");
            TunSummaryText().Text(oss.str());

            auto panel = TunDiagListPanel();
            panel.Children().Clear();
            auto items = d.GetNamedArray(L"items");
            for (uint32_t i = 0; i < items.Size(); ++i)
            {
                auto it = items.GetObjectAt(i);
                std::wstring sev = JsonStr(it, L"severity", L"ok");
                Border card;
                card.CornerRadius({ 6, 6, 6, 6 });
                card.Padding({ 12, 10, 12, 10 });
                card.BorderThickness({ 1, 1, 1, 1 });
                card.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
                if (sev == L"error") card.BorderBrush(ThemeBrush(L"SystemFillColorCriticalBrush"));
                else if (sev == L"warning") card.BorderBrush(ThemeBrush(L"SystemFillColorCautionBrush"));
                else card.BorderBrush(ThemeBrush(L"SystemFillColorSuccessBrush"));

                StackPanel sp;
                sp.Spacing(4);
                TextBlock title;
                title.Text((sev == L"error" ? L"[异常] " : (sev == L"warning" ? L"[警告] " : L"[正常] ")) + JsonStr(it, L"title"));
                title.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
                TextBlock detail; detail.Text(JsonStr(it, L"detail")); detail.TextWrapping(TextWrapping::Wrap); detail.FontSize(12); detail.Opacity(0.85);
                TextBlock rec; rec.Text(L"建议：" + JsonStr(it, L"recommendation")); rec.TextWrapping(TextWrapping::Wrap); rec.FontSize(12); rec.Opacity(0.7);
                sp.Children().Append(title); sp.Children().Append(detail); sp.Children().Append(rec);
                card.Child(sp);
                panel.Children().Append(card);
            }
        });
    }

    void MainWindow::OnRefreshTunClick(IInspectable const&, RoutedEventArgs const&) { LoadTunDiagnostics(); }

    void MainWindow::OnSaveTunCompatClick(IInspectable const&, RoutedEventArgs const&)
    {
        JsonObject opts;
        opts.Insert(L"ensure_auto_detect_interface", JsonValue::CreateBooleanValue(TunAutoDetectSwitch().IsOn()));
        opts.Insert(L"ensure_sniffer_for_fake_ip", JsonValue::CreateBooleanValue(TunSnifferSwitch().IsOn()));
        opts.Insert(L"relax_strict_route_for_lan", JsonValue::CreateBooleanValue(TunRelaxStrictSwitch().IsOn()));

        JsonArray cidrs;
        std::wstring raw(TunExcludeCidrBox().Text());
        std::wstringstream ss(raw);
        std::wstring item;
        while (std::getline(ss, item, L','))
        {
            auto b = item.find_first_not_of(L" \t\r\n");
            auto e = item.find_last_not_of(L" \t\r\n");
            if (b != std::wstring::npos && e != std::wstring::npos)
                cidrs.Append(JsonValue::CreateStringValue(item.substr(b, e - b + 1)));
        }
        opts.Insert(L"route_exclude_addresses", cidrs);

        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "update_tun_compat", CoreBridge::WideToUtf8(std::wstring(opts.Stringify())),
            [this](bool ok, IJsonValue, std::wstring err) {
                SetBusy(false);
                if (ok) ShowInfo(InfoBarSeverity::Success, L"TUN 兼容策略已应用", L"已更新托管脚本并同步至 Clash 内核。");
                else ShowInfo(InfoBarSeverity::Error, L"应用失败", err);
                LoadTunDiagnostics();
            });
    }

    // ==================== 5. BACKUP & ROLLBACK PAGE ====================

    void MainWindow::LoadBackups()
    {
        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "list_backups", "{}", [this](bool ok, IJsonValue data, std::wstring err) {
            SetBusy(false);
            auto panel = BackupsListPanel();
            panel.Children().Clear();
            if (!ok || !data || data.ValueType() != JsonValueType::Array)
            {
                ShowInfo(InfoBarSeverity::Error, L"加载备份失败", err);
                return;
            }
            auto arr = data.GetArray();
            if (arr.Size() == 0)
            {
                TextBlock empty; empty.Text(L"暂无备份快照。每次应用配置时会自动创建快照，也可点击上方手动创建。"); empty.Opacity(0.75);
                panel.Children().Append(empty);
                return;
            }
            for (uint32_t i = 0; i < arr.Size(); ++i)
            {
                auto b = arr.GetObjectAt(i);
                std::wstring bid = JsonStr(b, L"id");
                std::wstring reason = JsonStr(b, L"reason");
                std::wstring created = JsonStr(b, L"created_at");
                int enCnt = (int)JsonNum(b, L"enabled_port_count");
                int totCnt = (int)JsonNum(b, L"total_port_count");

                Border card;
                card.CornerRadius({ 6, 6, 6, 6 });
                card.Padding({ 12, 10, 12, 10 });
                card.BorderThickness({ 1, 1, 1, 1 });
                card.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
                card.BorderBrush(ThemeBrush(L"CardStrokeColorDefaultBrush"));

                Grid g;
                ColumnDefinition c0, c1;
                c0.Width(GridLengthHelper::FromValueAndType(1, GridUnitType::Star));
                c1.Width(GridLengthHelper::Auto());
                g.ColumnDefinitions().Append(c0); g.ColumnDefinitions().Append(c1);

                StackPanel sp; sp.Spacing(2);
                TextBlock t1; t1.Text(bid + L"  ·  " + reason); t1.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
                TextBlock t2; t2.Text(L"时间: " + created + L"  |  启用端口: " + std::to_wstring(enCnt) + L"/" + std::to_wstring(totCnt)); t2.FontSize(12); t2.Opacity(0.75);
                sp.Children().Append(t1); sp.Children().Append(t2);
                Grid::SetColumn(sp, 0); g.Children().Append(sp);

                StackPanel btns; btns.Orientation(Orientation::Horizontal); btns.Spacing(6); btns.VerticalAlignment(VerticalAlignment::Center);
                Button rbBtn; rbBtn.Content(box_value(L"回滚到此快照"));
                rbBtn.Click([this, bid](IInspectable const&, RoutedEventArgs const&) {
                    JsonObject req; req.Insert(L"id", JsonValue::CreateStringValue(bid));
                    SetBusy(true);
                    m_core.InvokeAsync(this->DispatcherQueue(), "rollback_backup", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                        [this, bid](bool ok2, IJsonValue, std::wstring err2) {
                            SetBusy(false);
                            if (ok2) ShowInfo(InfoBarSeverity::Success, L"回滚成功", L"已恢复至快照 " + bid + L" 并重载 Clash 内核。");
                            else ShowInfo(InfoBarSeverity::Error, L"回滚失败", err2);
                            LoadBackups();
                        });
                });
                Button delBtn; delBtn.Content(box_value(L"删除"));
                delBtn.Click([this, bid](IInspectable const&, RoutedEventArgs const&) {
                    JsonObject req; req.Insert(L"id", JsonValue::CreateStringValue(bid));
                    m_core.InvokeAsync(this->DispatcherQueue(), "delete_backup", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                        [this](bool, IJsonValue, std::wstring) { LoadBackups(); });
                });
                btns.Children().Append(rbBtn); btns.Children().Append(delBtn);
                Grid::SetColumn(btns, 1); g.Children().Append(btns);

                card.Child(g);
                panel.Children().Append(card);
            }
        });
    }

    void MainWindow::OnCreateBackupClick(IInspectable const&, RoutedEventArgs const&)
    {
        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "create_backup", R"({"reason":"手动创建快照"})",
            [this](bool ok, IJsonValue, std::wstring err) {
                SetBusy(false);
                if (ok) ShowInfo(InfoBarSeverity::Success, L"快照已创建", L"已保存 Script.js、clash-verge.yaml 与 PortPilot 配置。");
                else ShowInfo(InfoBarSeverity::Error, L"创建失败", err);
                LoadBackups();
            });
    }

    void MainWindow::OnExportConfigClick(IInspectable const&, RoutedEventArgs const&)
    {
        m_core.InvokeAsync(this->DispatcherQueue(), "export_config_json", "{}", [this](bool ok, IJsonValue data, std::wstring err) {
            if (ok && data && data.ValueType() == JsonValueType::Object)
            {
                CopyToClipboard(JsonStr(data.GetObject(), L"json"));
                ShowInfo(InfoBarSeverity::Success, L"配置已导出到剪贴板", L"完整 PortPilot JSON 配置已复制，可直接保存为备份文件。");
            }
            else
            {
                ShowInfo(InfoBarSeverity::Error, L"导出失败", err);
            }
        });
    }

    void MainWindow::OnImportConfigClick(IInspectable const&, RoutedEventArgs const&)
    {
        ContentDialog dlg;
        dlg.XamlRoot(this->Content().XamlRoot());
        dlg.Title(box_value(L"导入 PortPilot 配置 JSON"));
        dlg.PrimaryButtonText(L"导入");
        dlg.CloseButtonText(L"取消");

        TextBox box;
        box.AcceptsReturn(true);
        box.Height(260);
        box.MinWidth(460);
        box.FontFamily(FontFamily(L"Consolas"));
        box.PlaceholderText(L"在此粘贴导出的 JSON 配置...");
        dlg.Content(box);

        dlg.PrimaryButtonClick([this, box](ContentDialog const&, ContentDialogButtonClickEventArgs const&) {
            JsonObject req;
            req.Insert(L"json", JsonValue::CreateStringValue(box.Text()));
            SetBusy(true);
            m_core.InvokeAsync(this->DispatcherQueue(), "import_config_json", CoreBridge::WideToUtf8(std::wstring(req.Stringify())),
                [this](bool ok, IJsonValue, std::wstring err) {
                    SetBusy(false);
                    if (ok) ShowInfo(InfoBarSeverity::Success, L"配置已导入", L"请点击「立即同步应用」使导入的端口生效。");
                    else ShowInfo(InfoBarSeverity::Error, L"导入失败", err);
                });
        });
        dlg.ShowAsync();
    }

    void MainWindow::OnRefreshBackupsClick(IInspectable const&, RoutedEventArgs const&) { LoadBackups(); }

    void MainWindow::OnCleanAllInjectionsClick(IInspectable const&, RoutedEventArgs const&)
    {
        ContentDialog dlg;
        dlg.XamlRoot(this->Content().XamlRoot());
        dlg.Title(box_value(L"确认清理全部 PortPilot 注入？"));
        dlg.Content(box_value(L"此操作将移除 Clash Verge Rev 的 Script.js 托管块和所有 portpilot 监听器并重载内核（操作前会自动创建快照备份）。"));
        dlg.PrimaryButtonText(L"确认清理");
        dlg.CloseButtonText(L"取消");
        dlg.PrimaryButtonClick([this](ContentDialog const&, ContentDialogButtonClickEventArgs const&) {
            SetBusy(true);
            m_core.InvokeAsync(this->DispatcherQueue(), "clean_all_injections", "{}", [this](bool ok, IJsonValue, std::wstring err) {
                SetBusy(false);
                if (ok) ShowInfo(InfoBarSeverity::Success, L"清理完成", L"Clash Verge Rev 已恢复干净状态，所有 PortPilot 映射端口已停用。");
                else ShowInfo(InfoBarSeverity::Error, L"清理失败", err);
                LoadBackups();
            });
        });
        dlg.ShowAsync();
    }

    // ==================== 6. HISTORY & LOGS PAGE ====================

    void MainWindow::OnLogTabChanged(IInspectable const&, RoutedEventArgs const&)
    {
        if (!HistorySubPanel() || !AppLogsSubPanel() || !CoreLogsSubPanel()) return;
        bool h = TabHistoryBtn().IsChecked().GetBoolean();
        bool a = TabAppLogsBtn().IsChecked().GetBoolean();
        bool c = TabCoreLogsBtn().IsChecked().GetBoolean();
        HistorySubPanel().Visibility(h ? Visibility::Visible : Visibility::Collapsed);
        AppLogsSubPanel().Visibility(a ? Visibility::Visible : Visibility::Collapsed);
        CoreLogsSubPanel().Visibility(c ? Visibility::Visible : Visibility::Collapsed);
        if (h) LoadHistory();
        if (a) LoadAppLogs();
    }

    void MainWindow::LoadHistory()
    {
        m_core.InvokeAsync(this->DispatcherQueue(), "get_history", R"({"limit":200})", [this](bool ok, IJsonValue data, std::wstring) {
            auto panel = HistoryListPanel();
            panel.Children().Clear();
            if (!ok || !data || data.ValueType() != JsonValueType::Array) return;
            auto arr = data.GetArray();
            if (arr.Size() == 0)
            {
                TextBlock empty; empty.Text(L"暂无运行记录。"); empty.Opacity(0.7);
                panel.Children().Append(empty);
                return;
            }
            for (uint32_t i = 0; i < arr.Size(); ++i)
            {
                auto h = arr.GetObjectAt(i);
                bool succ = JsonBool(h, L"success", true);
                Border card;
                card.CornerRadius({ 6, 6, 6, 6 });
                card.Padding({ 10, 8, 10, 8 });
                card.BorderThickness({ 1, 1, 1, 1 });
                card.Background(ThemeBrush(L"CardBackgroundFillColorDefaultBrush"));
                card.BorderBrush(succ ? ThemeBrush(L"SystemFillColorSuccessBrush") : ThemeBrush(L"SystemFillColorCriticalBrush"));

                StackPanel sp; sp.Spacing(2);
                TextBlock t1;
                t1.Text((succ ? L"[成功] " : L"[失败] ") + JsonStr(h, L"summary") + L"  (" + std::to_wstring((uint64_t)JsonNum(h, L"duration_ms")) + L" ms)");
                t1.FontWeight(winrt::Microsoft::UI::Text::FontWeights::SemiBold());
                TextBlock t2;
                t2.Text(JsonStr(h, L"timestamp") + L"  ·  " + JsonStr(h, L"action") + L"  ·  " + JsonStr(h, L"target"));
                t2.FontSize(12); t2.Opacity(0.7);
                sp.Children().Append(t1); sp.Children().Append(t2);
                std::wstring det = JsonStr(h, L"details");
                if (!det.empty())
                {
                    TextBlock t3; t3.Text(det); t3.FontSize(12); t3.TextWrapping(TextWrapping::Wrap); t3.Opacity(0.8);
                    sp.Children().Append(t3);
                }
                card.Child(sp);
                panel.Children().Append(card);
            }
        });
    }

    void MainWindow::LoadAppLogs()
    {
        m_core.InvokeAsync(this->DispatcherQueue(), "get_app_logs", R"({"max_lines":300})", [this](bool ok, IJsonValue data, std::wstring) {
            if (!ok || !data || data.ValueType() != JsonValueType::Array) return;
            auto arr = data.GetArray();
            std::wostringstream oss;
            for (uint32_t i = 0; i < arr.Size(); ++i)
                oss << std::wstring(arr.GetStringAt(i)) << L"\r\n";
            AppLogsTextBox().Text(oss.str());
        });
    }

    void MainWindow::OnRefreshHistoryClick(IInspectable const&, RoutedEventArgs const&) { LoadHistory(); }
    void MainWindow::OnClearHistoryClick(IInspectable const&, RoutedEventArgs const&)
    {
        m_core.InvokeAsync(this->DispatcherQueue(), "clear_history", "{}", [this](bool, IJsonValue, std::wstring) { LoadHistory(); });
    }
    void MainWindow::OnRefreshAppLogsClick(IInspectable const&, RoutedEventArgs const&) { LoadAppLogs(); }
    void MainWindow::OnOpenLogsFolderClick(IInspectable const&, RoutedEventArgs const&)
    {
        if (!m_dataDir.empty()) OpenFolderInExplorer(m_dataDir + L"\\logs");
    }

    void MainWindow::OnToggleCoreLogsStreamClick(IInspectable const&, RoutedEventArgs const&)
    {
        m_coreLogStreaming = !m_coreLogStreaming;
        if (m_coreLogStreaming)
        {
            ToggleCoreLogStreamBtn().Content(box_value(L"暂停内核实时日志"));
            m_core.StartStream("logs");
        }
        else
        {
            ToggleCoreLogStreamBtn().Content(box_value(L"开启内核实时日志"));
            m_core.StopStream("logs");
        }
    }

    void MainWindow::OnClearCoreLogsClick(IInspectable const&, RoutedEventArgs const&)
    {
        m_coreLogLines.clear();
        CoreLogsTextBox().Text(L"");
    }

    // ==================== 7. SETTINGS PAGE ====================

    void MainWindow::LoadSettings()
    {
        SetDataDirLabel().Text(m_dataDir);
        m_core.InvokeAsync(this->DispatcherQueue(), "get_settings", "{}", [this](bool ok, IJsonValue data, std::wstring) {
            if (!ok || !data || data.ValueType() != JsonValueType::Object) return;
            auto s = data.GetObject();
            SetCvDirBox().Text(JsonStr(s, L"clash_verge_data_dir"));
            SetMihomoExeBox().Text(JsonStr(s, L"mihomo_exe_path"));
            std::wstring cm = JsonStr(s, L"controller_mode", L"auto");
            SetControllerModeCombo().SelectedIndex(cm == L"named_pipe" ? 1 : (cm == L"tcp" ? 2 : 0));
            SetCustomPipeBox().Text(JsonStr(s, L"custom_pipe_name"));
            SetCustomTcpBox().Text(JsonStr(s, L"custom_tcp_addr"));
            SetCustomSecretBox().Text(JsonStr(s, L"custom_secret"));
            SetSpeedUrlBox().Text(JsonStr(s, L"speedtest_url", L"https://www.gstatic.com/generate_204"));
            SetSpeedTimeoutBox().Text(std::to_wstring((int)JsonNum(s, L"speedtest_timeout_ms", 5000)));
            SetStartPortBox().Text(std::to_wstring((int)JsonNum(s, L"default_start_port", 10001)));
            SetMaxBackupsBox().Text(std::to_wstring((int)JsonNum(s, L"max_backups", 30)));
            SetHideGroupsSwitch().IsOn(JsonBool(s, L"hide_groups_in_clash_verge", true));
        });
    }

    void MainWindow::OnOpenDataFolderClick(IInspectable const&, RoutedEventArgs const&)
    {
        OpenFolderInExplorer(m_dataDir);
    }

    void MainWindow::OnSaveSettingsClick(IInspectable const&, RoutedEventArgs const&)
    {
        JsonObject s;
        if (!SetCvDirBox().Text().empty()) s.Insert(L"clash_verge_data_dir", JsonValue::CreateStringValue(SetCvDirBox().Text()));
        if (!SetMihomoExeBox().Text().empty()) s.Insert(L"mihomo_exe_path", JsonValue::CreateStringValue(SetMihomoExeBox().Text()));
        std::wstring modeTag = L"auto";
        if (auto ci = SetControllerModeCombo().SelectedItem().try_as<ComboBoxItem>())
            modeTag = std::wstring(ci.Tag().as<hstring>());
        s.Insert(L"controller_mode", JsonValue::CreateStringValue(modeTag));
        if (!SetCustomPipeBox().Text().empty()) s.Insert(L"custom_pipe_name", JsonValue::CreateStringValue(SetCustomPipeBox().Text()));
        if (!SetCustomTcpBox().Text().empty()) s.Insert(L"custom_tcp_addr", JsonValue::CreateStringValue(SetCustomTcpBox().Text()));
        if (!SetCustomSecretBox().Text().empty()) s.Insert(L"custom_secret", JsonValue::CreateStringValue(SetCustomSecretBox().Text()));
        s.Insert(L"speedtest_url", JsonValue::CreateStringValue(SetSpeedUrlBox().Text()));
        s.Insert(L"speedtest_timeout_ms", JsonValue::CreateNumberValue(std::max(1000, _wtoi(SetSpeedTimeoutBox().Text().c_str()))));
        s.Insert(L"default_start_port", JsonValue::CreateNumberValue(std::clamp(_wtoi(SetStartPortBox().Text().c_str()), 1024, 65000)));
        s.Insert(L"max_backups", JsonValue::CreateNumberValue(std::clamp(_wtoi(SetMaxBackupsBox().Text().c_str()), 1, 200)));
        s.Insert(L"hide_groups_in_clash_verge", JsonValue::CreateBooleanValue(SetHideGroupsSwitch().IsOn()));

        SetBusy(true);
        m_core.InvokeAsync(this->DispatcherQueue(), "update_settings", CoreBridge::WideToUtf8(std::wstring(s.Stringify())),
            [this](bool ok, IJsonValue, std::wstring err) {
                SetBusy(false);
                if (ok) ShowInfo(InfoBarSeverity::Success, L"设置已保存", L"已保存设置并重新连接内核。");
                else ShowInfo(InfoBarSeverity::Error, L"保存设置失败", err);
                LoadDashboardAndProxies();
            });
    }
}
