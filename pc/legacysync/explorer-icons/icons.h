// LegacySync's Explorer icons (ADR-0037 L-A, R66): what the filter above
// Windows' own MTP driver answers, apart from the driver framework so
// check.cpp runs it in an ordinary program. One question is ours, a
// storage's icon (WPD_RESOURCE_ICON); every other command, and anything
// that goes wrong here, is left to Windows' driver untouched.
#pragma once
#include <windows.h>
#include <initguid.h>
#include <propkeydef.h>
#include <PortableDeviceTypes.h>
#include <PortableDevice.h>
#include <wrl/client.h>
#include <functional>
#include <map>
#include <mutex>
#include <string>
using Microsoft::WRL::ComPtr;
#ifdef ICONS_LOG // the test Windows only: every refusal, with its line
#include <stdio.h>
inline void note(const char* what, long a, long b, long c) {
    FILE* f = nullptr; if (fopen_s(&f, "C:\\rp\\filter\\log.txt", "a") || !f) return;
    fprintf(f, "%lu %s %ld %08lx %ld\n", GetTickCount(), what, a, (unsigned long)b, c); fclose(f);
}
#else
#define note(...) ((void)0)
#endif
#undef TRY // check.cpp has axim.h's
#define TRY(x) do { HRESULT h_ = (x); if (FAILED(h_)) { note(__FILE__ " refused, line", __LINE__, h_, 0); return h_; } } while (0)

class Icons {
public:
    // Asks the driver below: a command's values in, its answer's out.
    typedef std::function<HRESULT(IPortableDeviceValues*, ComPtr<IPortableDeviceValues>&)> Below;
    // Whether a request of this size is worth reading. A long one carries a
    // file's bytes, unless one of our icons is open: Explorer sends each
    // read with its whole empty buffer, 33,014 bytes (seen in the test
    // Windows, 2026-12-26; a flat 4096 here left every icon unread).
    bool worth(SIZE_T n) {
        if (n <= 4096) return n != 0;
        std::lock_guard<std::mutex> hold(lock); return n <= (4u << 20) && !readings.empty();
    }

    explicit Icons(HMODULE m) : module(m) {}

    // S_OK: `out` holds the whole answer. Anything else: pass it down.
    HRESULT answer(IPortableDeviceValues* in, IPortableDeviceValues* out, const Below& below) {
        PROPERTYKEY cmd;
        TRY(in->GetGuidValue(WPD_PROPERTY_COMMON_COMMAND_CATEGORY, &cmd.fmtid));
        if (cmd.fmtid != WPD_CATEGORY_OBJECT_RESOURCES) return S_FALSE;
        TRY(in->GetUnsignedIntegerValue(WPD_PROPERTY_COMMON_COMMAND_ID, &cmd.pid));
        HRESULT hr = S_FALSE; note("resource command", (long)cmd.pid, 0, 0);
        if (is(cmd, WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED)) hr = supported(in, out, below);
        else if (is(cmd, WPD_COMMAND_OBJECT_RESOURCES_GET_ATTRIBUTES)) hr = attributes(in, out, below);
        else if (is(cmd, WPD_COMMAND_OBJECT_RESOURCES_OPEN)) hr = open(in, out, below);
        else if (is(cmd, WPD_COMMAND_OBJECT_RESOURCES_READ)) hr = read(in, out);
        else if (is(cmd, WPD_COMMAND_OBJECT_RESOURCES_CLOSE)) hr = close(in);
        if (hr != S_OK) return hr;
        return out->SetErrorValue(WPD_PROPERTY_COMMON_HRESULT, S_OK);
    }

private:
    struct Reading { int icon; DWORD at; };
    HMODULE module;
    std::mutex lock;
    std::map<unsigned, Reading> readings;
    unsigned next = 1;

    static bool is(REFPROPERTYKEY a, REFPROPERTYKEY b) { return a.pid == b.pid && a.fmtid == b.fmtid; }
    template <class T> static HRESULT make(REFCLSID c, ComPtr<T>& p) { return CoCreateInstance(c, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&p)); }
    static HRESULT text(IPortableDeviceValues* v, REFPROPERTYKEY k, std::wstring& s) {
        LPWSTR p = nullptr; TRY(v->GetStringValue(k, &p)); s = p ? p : L""; CoTaskMemFree(p); return S_OK;
    }
    // The names the X51v gives its storages (boot/loader image/mtp.rs).
    static int named(const std::wstring& n) {
        if (n == L"SD Card") return 101;
        if (n == L"CF Card") return 102;
        if (n == L"Internal") return 103;
        return 0;
    }
    HRESULT bytes(int icon, const BYTE** p, DWORD* n) const {
        HRSRC r = FindResourceW(module, MAKEINTRESOURCEW(icon), (LPCWSTR)RT_RCDATA);
        if (!r) return E_FAIL;
        *p = (const BYTE*)LockResource(LoadResource(module, r)); *n = SizeofResource(module, r);
        return *p && *n ? S_OK : E_FAIL;
    }
    // Which icon an object has: only a storage by one of our names has one.
    // Windows' driver names storages "s..." and files "o...", so a file
    // costs no question; a storage's name is asked each time (a card can
    // take another's place).
    static HRESULT iconOf(IPortableDeviceValues* in, const Below& below, int* icon) {
        std::wstring id; *icon = 0;
        TRY(text(in, WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, id));
        if (id.empty() || id[0] != L's') return S_FALSE;
        ComPtr<IPortableDeviceValues> ask, got, vals; ComPtr<IPortableDeviceKeyCollection> keys;
        TRY(make(CLSID_PortableDeviceValues, ask)); TRY(make(CLSID_PortableDeviceKeyCollection, keys));
        TRY(keys->Add(WPD_FUNCTIONAL_OBJECT_CATEGORY)); TRY(keys->Add(WPD_STORAGE_DESCRIPTION)); TRY(keys->Add(WPD_OBJECT_NAME));
        TRY(ask->SetGuidValue(WPD_PROPERTY_COMMON_COMMAND_CATEGORY, WPD_COMMAND_OBJECT_PROPERTIES_GET.fmtid));
        TRY(ask->SetUnsignedIntegerValue(WPD_PROPERTY_COMMON_COMMAND_ID, WPD_COMMAND_OBJECT_PROPERTIES_GET.pid));
        TRY(ask->SetStringValue(WPD_PROPERTY_OBJECT_PROPERTIES_OBJECT_ID, id.c_str()));
        TRY(ask->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_KEYS, keys.Get()));
        // The asker's own context, which Windows' driver looks for.
        std::wstring who;
        if (SUCCEEDED(text(in, WPD_PROPERTY_COMMON_CLIENT_INFORMATION_CONTEXT, who))) TRY(ask->SetStringValue(WPD_PROPERTY_COMMON_CLIENT_INFORMATION_CONTEXT, who.c_str()));
        TRY(below(ask.Get(), got)); if (!got) return E_FAIL;
        TRY(got->GetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_VALUES, &vals));
        GUID cat; TRY(vals->GetGuidValue(WPD_FUNCTIONAL_OBJECT_CATEGORY, &cat));
        if (cat != WPD_FUNCTIONAL_CATEGORY_STORAGE) return S_FALSE;
        std::wstring n;
        if (SUCCEEDED(text(vals.Get(), WPD_STORAGE_DESCRIPTION, n))) *icon = named(n);
        if (!*icon && SUCCEEDED(text(vals.Get(), WPD_OBJECT_NAME, n))) *icon = named(n);
        return *icon ? S_OK : S_FALSE;
    }
    static HRESULT asksIcon(IPortableDeviceValues* in) {
        ComPtr<IPortableDeviceKeyCollection> k; TRY(in->GetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, &k));
        DWORD n; TRY(k->GetCount(&n)); if (n != 1) return S_FALSE;
        PROPERTYKEY key; TRY(k->GetAt(0, &key)); return is(key, WPD_RESOURCE_ICON) ? S_OK : S_FALSE;
    }

    HRESULT supported(IPortableDeviceValues* in, IPortableDeviceValues* out, const Below& below) {
        int icon; HRESULT hr = iconOf(in, below, &icon); if (hr != S_OK) return hr;
        ComPtr<IPortableDeviceKeyCollection> k; TRY(make(CLSID_PortableDeviceKeyCollection, k)); TRY(k->Add(WPD_RESOURCE_ICON));
        return out->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, k.Get());
    }
    HRESULT attributes(IPortableDeviceValues* in, IPortableDeviceValues* out, const Below& below) {
        HRESULT hr = asksIcon(in); if (hr != S_OK) return hr;
        int icon; hr = iconOf(in, below, &icon); if (hr != S_OK) return hr;
        const BYTE* p; DWORD n; TRY(bytes(icon, &p, &n));
        ComPtr<IPortableDeviceValues> a; TRY(make(CLSID_PortableDeviceValues, a));
        TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_READ, TRUE)); TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_WRITE, FALSE)); TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_DELETE, FALSE));
        TRY(a->SetUnsignedLargeIntegerValue(WPD_RESOURCE_ATTRIBUTE_TOTAL_SIZE, n)); TRY(a->SetUnsignedIntegerValue(WPD_RESOURCE_ATTRIBUTE_OPTIMAL_READ_BUFFER_SIZE, 32768));
        TRY(a->SetGuidValue(WPD_RESOURCE_ATTRIBUTE_FORMAT, WPD_OBJECT_FORMAT_ICON));
        return out->SetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_ATTRIBUTES, a.Get());
    }
    HRESULT open(IPortableDeviceValues* in, IPortableDeviceValues* out, const Below& below) {
        HRESULT hr = asksIcon(in); if (hr != S_OK) return hr;
        DWORD mode = STGM_READ; in->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_ACCESS_MODE, &mode);
        if (mode & (STGM_WRITE | STGM_READWRITE)) return S_FALSE;
        int icon; hr = iconOf(in, below, &icon); if (hr != S_OK) return hr;
        unsigned id;
        {
            std::lock_guard<std::mutex> hold(lock);
            // A program that never closed: its oldest goes, nothing grows.
            if (readings.size() >= 64) readings.erase(readings.begin());
            id = next++; readings[id] = { icon, 0 };
        }
        TRY(out->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, (PREFIX + std::to_wstring(id)).c_str()));
        return out->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_OPTIMAL_TRANSFER_BUFFER_SIZE, 32768);
    }
    const std::wstring PREFIX = L"legacysync-icon-";
    HRESULT ours(IPortableDeviceValues* in, unsigned* id) const {
        std::wstring c; TRY(text(in, WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c));
        if (c.compare(0, PREFIX.size(), PREFIX)) return S_FALSE;
        *id = wcstoul(c.c_str() + PREFIX.size(), nullptr, 10); return S_OK;
    }
    HRESULT read(IPortableDeviceValues* in, IPortableDeviceValues* out) {
        unsigned id; HRESULT hr = ours(in, &id); if (hr != S_OK) return hr;
        DWORD want; TRY(in->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, &want));
        std::lock_guard<std::mutex> hold(lock);
        auto r = readings.find(id); if (r == readings.end()) return E_INVALIDARG;
        const BYTE* p; DWORD n; TRY(bytes(r->second.icon, &p, &n));
        DWORD give = min(want, n - r->second.at);
        TRY(out->SetBufferValue(WPD_PROPERTY_OBJECT_RESOURCES_DATA, (BYTE*)p + r->second.at, give)); r->second.at += give;
        return out->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_READ, give);
    }
    HRESULT close(IPortableDeviceValues* in) {
        unsigned id; HRESULT hr = ours(in, &id); if (hr != S_OK) return hr;
        std::lock_guard<std::mutex> hold(lock); readings.erase(id); return S_OK;
    }
};
