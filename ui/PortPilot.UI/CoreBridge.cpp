#include "pch.h"
#include "CoreBridge.h"

using namespace winrt::Windows::Data::Json;

namespace PortPilotCore
{
    CoreBridge::~CoreBridge()
    {
        Shutdown();
    }

    std::wstring CoreBridge::Utf8ToWide(std::string const& utf8)
    {
        if (utf8.empty()) return L"";
        int len = MultiByteToWideChar(CP_UTF8, 0, utf8.data(), (int)utf8.size(), nullptr, 0);
        std::wstring result(len, L'\0');
        MultiByteToWideChar(CP_UTF8, 0, utf8.data(), (int)utf8.size(), result.data(), len);
        return result;
    }

    std::string CoreBridge::WideToUtf8(std::wstring const& wide)
    {
        if (wide.empty()) return "";
        int len = WideCharToMultiByte(CP_UTF8, 0, wide.data(), (int)wide.size(), nullptr, 0, nullptr, nullptr);
        std::string result(len, '\0');
        WideCharToMultiByte(CP_UTF8, 0, wide.data(), (int)wide.size(), result.data(), len, nullptr, nullptr);
        return result;
    }

    std::wstring CoreBridge::FormatBytes(uint64_t bytes)
    {
        const wchar_t* units[] = { L"B", L"KB", L"MB", L"GB", L"TB" };
        double val = static_cast<double>(bytes);
        int idx = 0;
        while (val >= 1024.0 && idx < 4)
        {
            val /= 1024.0;
            ++idx;
        }
        std::wostringstream oss;
        oss << std::fixed << std::setprecision(idx == 0 ? 0 : 1) << val << L" " << units[idx];
        return oss.str();
    }

    std::wstring CoreBridge::FormatSpeed(uint64_t bytesPerSec)
    {
        return FormatBytes(bytesPerSec) + L"/s";
    }

    void __cdecl CoreBridge::StaticEventTrampoline(void* userData, const char* eventJsonUtf8)
    {
        auto* self = static_cast<CoreBridge*>(userData);
        if (!self || !self->m_alive.load() || !eventJsonUtf8) return;
        std::string copy(eventJsonUtf8);
        if (self->m_onEvent)
        {
            self->m_onEvent(copy);
        }
    }

    bool CoreBridge::Initialize(EventHandler onEvent, std::wstring& outError)
    {
        std::lock_guard<std::mutex> lock(m_mutex);
        m_onEvent = std::move(onEvent);

        wchar_t exePath[MAX_PATH] = {};
        GetModuleFileNameW(nullptr, exePath, MAX_PATH);
        std::wstring dir(exePath);
        auto slash = dir.find_last_of(L"\\/");
        if (slash != std::wstring::npos) dir = dir.substr(0, slash + 1);
        std::wstring dllPath = dir + L"portpilot_core.dll";

        m_dll = LoadLibraryW(dllPath.c_str());
        if (!m_dll)
        {
            m_dll = LoadLibraryW(L"portpilot_core.dll");
        }
        if (!m_dll)
        {
            outError = L"无法加载核心引擎 portpilot_core.dll，请确认该文件与 PortPilot.exe 位于同一目录。";
            return false;
        }

        m_fnInit = reinterpret_cast<FnInit>(GetProcAddress(m_dll, "pp_init"));
        m_fnShutdown = reinterpret_cast<FnShutdown>(GetProcAddress(m_dll, "pp_shutdown"));
        m_fnInvoke = reinterpret_cast<FnInvoke>(GetProcAddress(m_dll, "pp_invoke_json"));
        m_fnFree = reinterpret_cast<FnFree>(GetProcAddress(m_dll, "pp_free_string"));
        m_fnStartStream = reinterpret_cast<FnStream>(GetProcAddress(m_dll, "pp_start_stream"));
        m_fnStopStream = reinterpret_cast<FnStream>(GetProcAddress(m_dll, "pp_stop_stream"));

        if (!m_fnInit || !m_fnShutdown || !m_fnInvoke || !m_fnFree || !m_fnStartStream || !m_fnStopStream)
        {
            outError = L"portpilot_core.dll 导出符号不完整，请重新构建。";
            return false;
        }

        m_alive.store(true);
        m_handle = m_fnInit(nullptr, &CoreBridge::StaticEventTrampoline, this);
        if (!m_handle)
        {
            m_alive.store(false);
            outError = L"初始化 Rust 核心引擎失败。";
            return false;
        }
        return true;
    }

    void CoreBridge::Shutdown()
    {
        m_alive.store(false);
        std::lock_guard<std::mutex> lock(m_mutex);
        if (m_handle && m_fnStopStream)
        {
            m_fnStopStream(m_handle, "all");
        }
        if (m_handle && m_fnShutdown)
        {
            m_fnShutdown(m_handle);
            m_handle = nullptr;
        }
        if (m_dll)
        {
            FreeLibrary(m_dll);
            m_dll = nullptr;
        }
    }

    void CoreBridge::InvokeAsync(
        winrt::Microsoft::UI::Dispatching::DispatcherQueue const& dispatcher,
        std::string action,
        std::string payloadJson,
        std::function<void(bool ok, IJsonValue data, std::wstring error)> onComplete)
    {
        if (!m_alive.load() || !m_handle || !m_fnInvoke)
        {
            if (onComplete)
            {
                dispatcher.TryEnqueue([onComplete]() {
                    onComplete(false, nullptr, L"核心引擎未就绪");
                });
            }
            return;
        }

        std::thread([this, dispatcher, action = std::move(action), payloadJson = std::move(payloadJson), onComplete = std::move(onComplete)]() {
            if (!m_alive.load()) return;

            char* raw = m_fnInvoke(m_handle, action.c_str(), payloadJson.c_str());
            std::string jsonUtf8;
            if (raw)
            {
                jsonUtf8 = raw;
                m_fnFree(raw);
            }

            if (!m_alive.load() || !onComplete) return;

            dispatcher.TryEnqueue([jsonUtf8 = std::move(jsonUtf8), onComplete = std::move(onComplete)]() {
                if (jsonUtf8.empty())
                {
                    onComplete(false, nullptr, L"核心返回空响应");
                    return;
                }
                try
                {
                    JsonObject obj = JsonObject::Parse(Utf8ToWide(jsonUtf8));
                    bool ok = obj.GetNamedBoolean(L"ok", false);
                    if (ok)
                    {
                        IJsonValue data = obj.HasKey(L"data") ? obj.Lookup(L"data") : nullptr;
                        onComplete(true, data, L"");
                    }
                    else
                    {
                        std::wstring err = std::wstring(obj.GetNamedString(L"error", L"操作失败"));
                        onComplete(false, nullptr, err);
                    }
                }
                catch (...)
                {
                    onComplete(false, nullptr, L"解析核心响应 JSON 失败");
                }
            });
        }).detach();
    }

    void CoreBridge::StartStream(std::string const& kind)
    {
        if (m_alive.load() && m_handle && m_fnStartStream)
        {
            m_fnStartStream(m_handle, kind.c_str());
        }
    }

    void CoreBridge::StopStream(std::string const& kind)
    {
        if (m_alive.load() && m_handle && m_fnStopStream)
        {
            m_fnStopStream(m_handle, kind.c_str());
        }
    }
}
