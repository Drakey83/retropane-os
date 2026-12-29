// axim.h asked the questions Explorer asks, in this process, no driver loaded.
#include "axim.h"
#include <stdio.h>
HMODULE g_module;
static ComPtr<IPortableDeviceValues> ask(Axim& a, REFPROPERTYKEY cmd, HRESULT* hr, ComPtr<IPortableDeviceValues> in) {
    ComPtr<IPortableDeviceValues> out; CoCreateInstance(CLSID_PortableDeviceValues, nullptr, 1, IID_PPV_ARGS(&out));
    in->SetGuidValue(WPD_PROPERTY_COMMON_COMMAND_CATEGORY, cmd.fmtid); in->SetUnsignedIntegerValue(WPD_PROPERTY_COMMON_COMMAND_ID, cmd.pid);
    HRESULT h = a.dispatch(in.Get(), out.Get()); if (SUCCEEDED(h)) out->GetErrorValue(WPD_PROPERTY_COMMON_HRESULT, hr); else *hr = h; return out;
}
static ComPtr<IPortableDeviceValues> vals() { ComPtr<IPortableDeviceValues> v; CoCreateInstance(CLSID_PortableDeviceValues, nullptr, 1, IID_PPV_ARGS(&v)); return v; }
int main() {
    CoInitializeEx(0, COINIT_MULTITHREADED); g_module = GetModuleHandle(0); Axim a; HRESULT hr; int bad = 0;
    auto in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_ENUMERATION_PARENT_ID, L"DEVICE"); auto out = ask(a, WPD_COMMAND_OBJECT_ENUMERATION_START_FIND, &hr, in);
    LPWSTR c; out->GetStringValue(WPD_PROPERTY_OBJECT_ENUMERATION_CONTEXT, &c);
    in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_ENUMERATION_CONTEXT, c); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_ENUMERATION_NUM_OBJECTS_REQUESTED, 10);
    out = ask(a, WPD_COMMAND_OBJECT_ENUMERATION_FIND_NEXT, &hr, in);
    ComPtr<IPortableDevicePropVariantCollection> l; out->GetIPortableDevicePropVariantCollectionValue(WPD_PROPERTY_OBJECT_ENUMERATION_OBJECT_IDS, &l);
    DWORD n = 0; l->GetCount(&n); printf("storages %lu hr %lx\n", n, hr); bad += n != 4;
    for (DWORD i = 0; i < n; i++) {
        PROPVARIANT pv; PropVariantInit(&pv); l->GetAt(i, &pv);
        in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_PROPERTIES_OBJECT_ID, pv.pwszVal); out = ask(a, WPD_COMMAND_OBJECT_PROPERTIES_GET_ALL, &hr, in);
        ComPtr<IPortableDeviceValues> p; out->GetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_VALUES, &p); LPWSTR name = nullptr; p->GetStringValue(WPD_OBJECT_NAME, &name); DWORD np; p->GetCount(&np);
        in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, pv.pwszVal); out = ask(a, WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED, &hr, in);
        ComPtr<IPortableDeviceKeyCollection> k; out->GetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, &k); DWORD nk = 9; k->GetCount(&nk); bad += nk != (i < 3 ? 1u : 0u);
        printf("%ls: %lu properties, %lu icon", name, np, nk);
        if (nk) {
            in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, pv.pwszVal); in->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, k.Get()); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_ACCESS_MODE, STGM_READ);
            out = ask(a, WPD_COMMAND_OBJECT_RESOURCES_OPEN, &hr, in); LPWSTR rc = nullptr; out->GetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, &rc);
            std::string all; for (;;) { in = vals(); in->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, rc); in->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, 32768); out = ask(a, WPD_COMMAND_OBJECT_RESOURCES_READ, &hr, in);
                DWORD g = 0; out->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_READ, &g); if (!g) break; BYTE* b; DWORD nb; out->GetBufferValue(WPD_PROPERTY_OBJECT_RESOURCES_DATA, &b, &nb); all.append((char*)b, nb); }
            FILE* f; fopen_s(&f, "check.ico", "wb"); fwrite(all.data(), 1, all.size(), f); fclose(f);
            for (int s : { 16, 32, 48, 96, 256 }) { HICON h = (HICON)LoadImageW(0, L"check.ico", IMAGE_ICON, s, s, LR_LOADFROMFILE); printf(" %d:%s", s, h ? "ok" : "FAIL"); bad += !h; }
            printf(" (%zu bytes)", all.size());
        }
        printf("\n");
    }
    printf(bad ? "BAD %d\n" : "all right\n", bad); return bad;
}
