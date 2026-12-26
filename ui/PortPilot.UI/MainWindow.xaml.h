#pragma once

#include "MainWindow.g.h"
#include "CoreBridge.h"

namespace winrt::PortPilot::implementation
{
    struct MainWindow : MainWindowT<MainWindow>
    {
        MainWindow();

        void OnTitleBarPaneToggleRequested(winrt::Microsoft::UI::Xaml::Controls::TitleBar const&, winrt::Windows::Foundation::IInspectable const&);
        void OnReconnectClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnNavSelectionChanged(winrt::Microsoft::UI::Xaml::Controls::NavigationView const&, winrt::Microsoft::UI::Xaml::Controls::NavigationViewSelectionChangedEventArgs const&);

        // Ports page actions
        void OnAddPortClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnBatchCreateClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnTestAllNodesClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnApplyAllClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnRefreshDashboardClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // Connections page actions
        void OnConnFilterChanged(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::Controls::SelectionChangedEventArgs const&);
        void OnConnSearchChanged(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::Controls::TextChangedEventArgs const&);
        void OnRefreshConnectionsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnCloseFilteredConnsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // Rules page actions
        void OnRuleFilterChanged(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::Controls::SelectionChangedEventArgs const&);
        void OnRuleSearchChanged(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::Controls::TextChangedEventArgs const&);
        void OnRefreshRulesClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // TUN page actions
        void OnRefreshTunClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnSaveTunCompatClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // Backup page actions
        void OnCreateBackupClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnExportConfigClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnImportConfigClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnRefreshBackupsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnCleanAllInjectionsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // Logs & history page actions
        void OnLogTabChanged(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnRefreshHistoryClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnClearHistoryClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnRefreshAppLogsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnOpenLogsFolderClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnToggleCoreLogsStreamClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnClearCoreLogsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

        // Settings page actions
        void OnOpenDataFolderClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);
        void OnSaveSettingsClick(winrt::Windows::Foundation::IInspectable const&, winrt::Microsoft::UI::Xaml::RoutedEventArgs const&);

    private:
        void SetBusy(bool busy);
        void ShowInfo(winrt::Microsoft::UI::Xaml::Controls::InfoBarSeverity severity, std::wstring const& title, std::wstring const& message);
        void HandleStreamEvent(std::string const& eventJson);

        void LoadDashboardAndProxies();
        void RenderPortsList();
        void OpenPortEditorDialog(winrt::Windows::Data::Json::JsonObject existingMapping);

        void LoadConnections();
        void RenderConnectionsList();

        void LoadRules();
        void RenderRulesList();

        void LoadTunDiagnostics();
        void LoadBackups();
        void LoadHistory();
        void LoadAppLogs();
        void LoadSettings();

        static void CopyToClipboard(std::wstring const& text);
        static void OpenFolderInExplorer(std::wstring const& folderPath);

        PortPilotCore::CoreBridge m_core;
        std::wstring m_currentPage = L"ports";
        std::wstring m_dataDir;
        bool m_coreLogStreaming = false;
        bool m_suppressPortEvents = false;

        // Cached state from Rust core
        winrt::Windows::Data::Json::JsonArray m_cachedPorts{ nullptr };
        std::vector<std::wstring> m_selectableNodes;
        winrt::Windows::Data::Json::JsonObject m_cachedConnections{ nullptr };
        winrt::Windows::Data::Json::JsonArray m_cachedRules{ nullptr };
        std::vector<std::wstring> m_coreLogLines;
    };
}

namespace winrt::PortPilot::factory_implementation
{
    struct MainWindow : MainWindowT<MainWindow, implementation::MainWindow>
    {
    };
}
