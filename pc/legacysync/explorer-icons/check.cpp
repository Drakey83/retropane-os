// The filter's answers above a pretend Axim that offers no icon of its own
// (tools/wpdprobe/pretend), in this process; then the built driver file asked
// for its entry point. No driver is installed.
#include "../../../tools/wpdprobe/pretend/axim.h"
#include "icons.h"
#include <wudfddi.h>
#include <stdio.h>
HMODULE g_module;
static int bad, passed;
static void want(bool ok, const char* what) { if (!ok) { bad++; printf("BAD: %s\n", what); } }
static ComPtr<IPortableDeviceValues> vals() { ComPtr<IPortableDeviceValues> v; CoCreateInstance(CLSID_PortableDeviceValues, nullptr, 1, IID_PPV_ARGS(&v)); return v; }
static Axim axim; static Icons* icons;
// The command's size on its way to the driver, as Windows packs it.
static DWORD size(IPortableDeviceValues* v) { ComPtr<IWpdSerializer> s; CoCreateInstance(CLSID_WpdSerializer, nullptr, 1, IID_PPV_ARGS(&s)); DWORD n = 0; s->GetSerializedSize(v, &n); return n; }
static HRESULT below(IPortableDeviceValues* in, ComPtr<IPortableDeviceValues>& out) { out = vals(); return axim.dispatch(in, out.Get()); }
static ComPtr<IPortableDeviceValues> ask(REFPROPERTYKEY cmd, HRESULT* hr, ComPtr<IPortableDeviceValues> in, const Icons::Below& b = below) {
    in->SetGuidValue(WPD_PROPERTY_COMMON_COMMAND_CATEGORY, cmd.fmtid); in->SetUnsignedIntegerValue(WPD_PROPERTY_COMMON_COMMAND_ID, cmd.pid);
    auto out = vals(); HRESULT h = icons->worth(size(in.Get())) ? icons->answer(in.Get(), out.Get(), b) : S_FALSE; passed = h != S_OK;
    if (passed) axim.dispatch(in.Get(), (out = vals()).Get());
    *hr = E_UNEXPECTED; out->GetErrorValue(WPD_PROPERTY_COMMON_HRESULT, hr); return out;
}
static ComPtr<IPortableDeviceValues> on(PCWSTR id, REFPROPERTYKEY res, DWORD mode = STGM_READ) {
    auto in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, id); ComPtr<IPortableDeviceKeyCollection> k; CoCreateInstance(CLSID_PortableDeviceKeyCollection, nullptr, 1, IID_PPV_ARGS(&k)); k->Add(res);
    in->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, k.Get()); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_ACCESS_MODE, mode); return in;
}
int main() {
    CoInitializeEx(0, COINIT_MULTITHREADED); HRESULT hr;
    HMODULE dll = LoadLibraryW(L"LegacySyncIcons.dll"); want(dll != 0, "the driver file loads"); g_module = dll; Icons i(dll); icons = &i;
    struct { PCWSTR id; bool icon; } t[] = { { L"s1", true }, { L"s2", true }, { L"s3", true }, { L"s4", false }, { L"DEVICE", false }, { L"f1", false }, { L"s9", false }, { L"", false } };
    std::string last; static BYTE room[32768]; // Explorer sends its empty buffer along
    want(!i.worth(33014), "a file's bytes aren't read while no icon is open");
    for (auto& x : t) {
        auto out = ask(WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED, &hr, on(x.id, WPD_RESOURCE_ICON)); want(passed == !x.icon, "only our storages are answered");
        ComPtr<IPortableDeviceKeyCollection> k; DWORD nk = 0; if (SUCCEEDED(out->GetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, &k))) k->GetCount(&nk); want(nk == (x.icon ? 1u : 0u), "the icon is offered");
        printf("%ls: %s", x.id, x.icon ? "icon" : "passed down");
        out = ask(WPD_COMMAND_OBJECT_RESOURCES_GET_ATTRIBUTES, &hr, on(x.id, WPD_RESOURCE_ICON)); want(passed == !x.icon, "attributes");
        out = ask(WPD_COMMAND_OBJECT_RESOURCES_OPEN, &hr, on(x.id, WPD_RESOURCE_DEFAULT)); want(passed, "a file's own bytes are never ours");
        out = ask(WPD_COMMAND_OBJECT_RESOURCES_OPEN, &hr, on(x.id, WPD_RESOURCE_ICON, STGM_READWRITE)); want(passed, "writing is never ours");
        out = ask(WPD_COMMAND_OBJECT_RESOURCES_OPEN, &hr, on(x.id, WPD_RESOURCE_ICON)); want(passed == !x.icon, "open");
        if (x.icon) {
            LPWSTR c = nullptr; out->GetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, &c); std::string all;
            for (;;) { auto in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, 32768); in->SetBufferValue(WPD_PROPERTY_OBJECT_RESOURCES_DATA, room, sizeof room); out = ask(WPD_COMMAND_OBJECT_RESOURCES_READ, &hr, in); want(!passed && hr == S_OK, "read");
                DWORD g = 0; out->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_READ, &g); if (!g) break; BYTE* b; DWORD nb; out->GetBufferValue(WPD_PROPERTY_OBJECT_RESOURCES_DATA, &b, &nb); all.append((char*)b, nb); CoTaskMemFree(b); }
            FILE* f; fopen_s(&f, "check.ico", "wb"); fwrite(all.data(), 1, all.size(), f); fclose(f);
            for (int s : { 16, 32, 48, 96, 256 }) want(LoadImageW(0, L"check.ico", IMAGE_ICON, s, s, LR_LOADFROMFILE) != 0, "the icon loads at every size");
            want(all != last, "each storage has its own"); last = all; printf(", %zu bytes", all.size());
            auto in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c); ask(WPD_COMMAND_OBJECT_RESOURCES_CLOSE, &hr, in); want(!passed, "close");
            in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, 10); ask(WPD_COMMAND_OBJECT_RESOURCES_READ, &hr, in); want(passed, "a closed one is no longer ours");
        }
        printf("\n");
    }
    // Windows' own contexts, other commands, and a driver below that fails.
    auto in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, L"7"); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, 10); ask(WPD_COMMAND_OBJECT_RESOURCES_READ, &hr, in); want(passed, "Windows' own reads go down");
    in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_PROPERTIES_OBJECT_ID, L"s1"); ask(WPD_COMMAND_OBJECT_PROPERTIES_GET_ALL, &hr, in); want(passed, "properties go down");
    auto dead = [](IPortableDeviceValues*, ComPtr<IPortableDeviceValues>&) { return HRESULT_FROM_WIN32(ERROR_SEM_TIMEOUT); };
    ask(WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED, &hr, on(L"s1", WPD_RESOURCE_ICON), dead); want(passed, "a silent driver below: passed down");
    auto none = [](IPortableDeviceValues*, ComPtr<IPortableDeviceValues>&) { return S_OK; };
    ask(WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED, &hr, on(L"s1", WPD_RESOURCE_ICON), none); want(passed, "an empty answer below: passed down");
    { auto e = vals(), o = vals(); want(icons->answer(e.Get(), o.Get(), below) != S_OK, "an empty question: passed down"); }
    for (int n = 0; n < 1000; n++) ask(WPD_COMMAND_OBJECT_RESOURCES_OPEN, &hr, on(L"s1", WPD_RESOURCE_ICON)); want(hr == S_OK, "a thousand opens never closed");
    typedef HRESULT(STDAPICALLTYPE * Get)(REFCLSID, REFIID, void**); auto get = (Get)GetProcAddress(dll, "DllGetClassObject"); CLSID id; CLSIDFromString(L"{2A9C7D41-5E13-4B86-A26F-0D71C43B95E8}", &id);
    ComPtr<IClassFactory> cf; ComPtr<IDriverEntry> de; want(get && SUCCEEDED(get(id, IID_PPV_ARGS(&cf))) && SUCCEEDED(cf->CreateInstance(nullptr, IID_PPV_ARGS(&de))), "the framework's entry point");
    printf(bad ? "BAD %d\n" : "all right\n", bad); return bad;
}
