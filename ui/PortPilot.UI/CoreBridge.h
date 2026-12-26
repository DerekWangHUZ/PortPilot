#pragma once

#include "pch.h"
#include "portpilot_core.h"

namespace PortPilotCore
{
    using EventHandler = std::function<void(std::string const& eventJson)>;

    class CoreBridge
    {
    public:
        CoreBridge() = default;
        ~CoreBridge();

        bool Initialize(EventHandler onEvent, std::wstring& outError);
        void Shutdown();

        // Invokes a Rust core action asynchronously on a background thread and posts the
        // parsed UTF-8 JSON response string back to the provided DispatcherQueue.
        void InvokeAsync(
            winrt::Microsoft::UI::Dispatching::DispatcherQueue const& dispatcher,
            std::string action,
            std::string payloadJson,
            std::function<void(bool ok, winrt::Windows::Data::Json::IJsonValue data, std::wstring error)> onComplete);

        void StartStream(std::string const& kind);
        void StopStream(std::string const& kind);

        static std::wstring Utf8ToWide(std::string const& utf8);
        static std::string WideToUtf8(std::wstring const& wide);
        static std::wstring FormatBytes(uint64_t bytes);
        static std::wstring FormatSpeed(uint64_t bytesPerSec);

    private:
        static void __cdecl StaticEventTrampoline(void* userData, const char* eventJsonUtf8);

        HMODULE m_dll = nullptr;
        PortPilotHandle* m_handle = nullptr;

        using FnInit = PortPilotHandle* (__cdecl*)(const char*, PortPilotEventCallback, void*);
        using FnShutdown = void(__cdecl*)(PortPilotHandle*);
        using FnInvoke = char* (__cdecl*)(PortPilotHandle*, const char*, const char*);
        using FnFree = void(__cdecl*)(char*);
        using FnStream = int32_t(__cdecl*)(PortPilotHandle*, const char*);

        FnInit m_fnInit = nullptr;
        FnShutdown m_fnShutdown = nullptr;
        FnInvoke m_fnInvoke = nullptr;
        FnFree m_fnFree = nullptr;
        FnStream m_fnStartStream = nullptr;
        FnStream m_fnStopStream = nullptr;

        std::mutex m_mutex;
        std::atomic<bool> m_alive{ false };
        EventHandler m_onEvent;
    };
}
