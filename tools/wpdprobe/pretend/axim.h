// The pretend Axim's portable-device side: one device, four storages, a folder
// in each. SD, CF and Internal offer WPD_RESOURCE_ICON; "No icon" offers none
// (the control). ADR-0037 L-A, R66.
#pragma once
#include <windows.h>
#include <initguid.h>
#include <propkeydef.h>
#include <PortableDeviceTypes.h>
#include <PortableDevice.h>
#include <wrl/client.h>
#include <map>
#include <string>
#include <vector>
using Microsoft::WRL::ComPtr;
#define TRY(x) do { HRESULT h_ = (x); if (FAILED(h_)) return h_; } while (0)
extern HMODULE g_module;

struct Obj { const wchar_t* id; const wchar_t* parent; const wchar_t* name; int icon; ULONGLONG size, free; bool removable; };
static const Obj OBJS[] = {
    { L"DEVICE", L"", L"Axim X51v", 0, 0, 0, false },
    { L"s1", L"DEVICE", L"SD Card", 101, 31914983424ull, 12884901888ull, true },
    { L"s2", L"DEVICE", L"CF Card", 102, 4080218931ull, 1288490188ull, true },
    { L"s3", L"DEVICE", L"Internal", 103, 268435456ull, 100663296ull, false },
#ifndef AXIM_THREE
    { L"s4", L"DEVICE", L"No icon", 0, 268435456ull, 100663296ull, true },
#endif
#ifdef AXIM_PICTURES
    { L"p0", L"s1", L"IMG_0000.jpg", 0, 0, 0, false },
    { L"p1", L"s2", L"IMG_0001.jpg", 0, 0, 0, false },
    { L"p2", L"s3", L"IMG_0002.jpg", 0, 0, 0, false },
    { L"p3", L"s1", L"IMG_0003.jpg", 0, 0, 0, false },
    { L"p4", L"s2", L"IMG_0004.jpg", 0, 0, 0, false },
    { L"p5", L"s3", L"IMG_0005.jpg", 0, 0, 0, false },
    { L"p6", L"s1", L"IMG_0006.jpg", 0, 0, 0, false },
    { L"p7", L"s2", L"IMG_0007.jpg", 0, 0, 0, false },
    { L"p8", L"s3", L"IMG_0008.jpg", 0, 0, 0, false },
    { L"p9", L"s1", L"IMG_0009.jpg", 0, 0, 0, false },
    { L"p10", L"s2", L"IMG_0010.jpg", 0, 0, 0, false },
    { L"p11", L"s3", L"IMG_0011.jpg", 0, 0, 0, false },
    { L"p12", L"s1", L"IMG_0012.jpg", 0, 0, 0, false },
    { L"p13", L"s2", L"IMG_0013.jpg", 0, 0, 0, false },
    { L"p14", L"s3", L"IMG_0014.jpg", 0, 0, 0, false },
    { L"p15", L"s1", L"IMG_0015.jpg", 0, 0, 0, false },
    { L"p16", L"s2", L"IMG_0016.jpg", 0, 0, 0, false },
    { L"p17", L"s3", L"IMG_0017.jpg", 0, 0, 0, false },
    { L"p18", L"s1", L"IMG_0018.jpg", 0, 0, 0, false },
    { L"p19", L"s2", L"IMG_0019.jpg", 0, 0, 0, false },
    { L"p20", L"s3", L"IMG_0020.jpg", 0, 0, 0, false },
    { L"p21", L"s1", L"IMG_0021.jpg", 0, 0, 0, false },
    { L"p22", L"s2", L"IMG_0022.jpg", 0, 0, 0, false },
    { L"p23", L"s3", L"IMG_0023.jpg", 0, 0, 0, false },
    { L"p24", L"s1", L"IMG_0024.jpg", 0, 0, 0, false },
    { L"p25", L"s2", L"IMG_0025.jpg", 0, 0, 0, false },
    { L"p26", L"s3", L"IMG_0026.jpg", 0, 0, 0, false },
    { L"p27", L"s1", L"IMG_0027.jpg", 0, 0, 0, false },
    { L"p28", L"s2", L"IMG_0028.jpg", 0, 0, 0, false },
    { L"p29", L"s3", L"IMG_0029.jpg", 0, 0, 0, false },
    { L"p30", L"s1", L"IMG_0030.jpg", 0, 0, 0, false },
    { L"p31", L"s2", L"IMG_0031.jpg", 0, 0, 0, false },
    { L"p32", L"s3", L"IMG_0032.jpg", 0, 0, 0, false },
    { L"p33", L"s1", L"IMG_0033.jpg", 0, 0, 0, false },
    { L"p34", L"s2", L"IMG_0034.jpg", 0, 0, 0, false },
    { L"p35", L"s3", L"IMG_0035.jpg", 0, 0, 0, false },
    { L"p36", L"s1", L"IMG_0036.jpg", 0, 0, 0, false },
    { L"p37", L"s2", L"IMG_0037.jpg", 0, 0, 0, false },
    { L"p38", L"s3", L"IMG_0038.jpg", 0, 0, 0, false },
    { L"p39", L"s1", L"IMG_0039.jpg", 0, 0, 0, false },
    { L"p40", L"s2", L"IMG_0040.jpg", 0, 0, 0, false },
    { L"p41", L"s3", L"IMG_0041.jpg", 0, 0, 0, false },
    { L"p42", L"s1", L"IMG_0042.jpg", 0, 0, 0, false },
    { L"p43", L"s2", L"IMG_0043.jpg", 0, 0, 0, false },
    { L"p44", L"s3", L"IMG_0044.jpg", 0, 0, 0, false },
    { L"p45", L"s1", L"IMG_0045.jpg", 0, 0, 0, false },
    { L"p46", L"s2", L"IMG_0046.jpg", 0, 0, 0, false },
    { L"p47", L"s3", L"IMG_0047.jpg", 0, 0, 0, false },
    { L"p48", L"s1", L"IMG_0048.jpg", 0, 0, 0, false },
    { L"p49", L"s2", L"IMG_0049.jpg", 0, 0, 0, false },
    { L"p50", L"s3", L"IMG_0050.jpg", 0, 0, 0, false },
    { L"p51", L"s1", L"IMG_0051.jpg", 0, 0, 0, false },
    { L"p52", L"s2", L"IMG_0052.jpg", 0, 0, 0, false },
    { L"p53", L"s3", L"IMG_0053.jpg", 0, 0, 0, false },
    { L"p54", L"s1", L"IMG_0054.jpg", 0, 0, 0, false },
    { L"p55", L"s2", L"IMG_0055.jpg", 0, 0, 0, false },
    { L"p56", L"s3", L"IMG_0056.jpg", 0, 0, 0, false },
    { L"p57", L"s1", L"IMG_0057.jpg", 0, 0, 0, false },
    { L"p58", L"s2", L"IMG_0058.jpg", 0, 0, 0, false },
    { L"p59", L"s3", L"IMG_0059.jpg", 0, 0, 0, false },
#endif
    { L"f1", L"s1", L"Music", 0, 0, 0, false },
    { L"f2", L"s2", L"Photos", 0, 0, 0, false },
    { L"f3", L"s3", L"My Documents", 0, 0, 0, false },
    { L"f4", L"s4", L"Folder", 0, 0, 0, false },
};
// AXIM_PLAIN: no icons of its own, for the filter above it to add.
#ifdef AXIM_PLAIN
#define ICON_OF(o) 0
#else
#define ICON_OF(o) ((o).icon)
#endif
inline const Obj* find(PCWSTR id) { for (auto& o : OBJS) if (id && !wcscmp(o.id, id)) return &o; return nullptr; }
inline bool same(REFPROPERTYKEY a, REFPROPERTYKEY b) { return a.pid == b.pid && a.fmtid == b.fmtid; }

class Axim {
    struct Find { std::wstring parent; size_t at; };
    struct Read { const BYTE* p; DWORD n, at; };
    std::map<std::wstring, Find> finds;
    std::map<std::wstring, Read> reads;
    unsigned next = 1;
    std::wstring ctx() { return std::to_wstring(next++); }

    static HRESULT icon(const Obj& o, const BYTE** p, DWORD* n) {
        if (!ICON_OF(o)) return HRESULT_FROM_WIN32(ERROR_NOT_FOUND);
        HRSRC r = FindResourceW(g_module, MAKEINTRESOURCEW(o.icon), (LPCWSTR)RT_RCDATA);
        if (!r) return HRESULT_FROM_WIN32(GetLastError());
        *p = (const BYTE*)LockResource(LoadResource(g_module, r)); *n = SizeofResource(g_module, r);
        return *p ? S_OK : E_FAIL;
    }
    template <class T> static HRESULT make(REFCLSID c, ComPtr<T>& p) { return CoCreateInstance(c, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&p)); }

    static HRESULT props(const Obj& o, IPortableDeviceValues* v) {
        bool dev = !*o.parent, store = o.size != 0;
        TRY(v->SetStringValue(WPD_OBJECT_ID, o.id));
        TRY(v->SetStringValue(WPD_OBJECT_PERSISTENT_UNIQUE_ID, (std::wstring(L"rp-") + o.id).c_str()));
        TRY(v->SetStringValue(WPD_OBJECT_PARENT_ID, o.parent));
        TRY(v->SetStringValue(WPD_OBJECT_NAME, o.name));
        bool pic = o.id[0] == L'p';
        TRY(v->SetGuidValue(WPD_OBJECT_FORMAT, pic ? WPD_OBJECT_FORMAT_EXIF : WPD_OBJECT_FORMAT_PROPERTIES_ONLY));
        TRY(v->SetGuidValue(WPD_OBJECT_CONTENT_TYPE, dev || store ? WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT : pic ? WPD_CONTENT_TYPE_IMAGE : WPD_CONTENT_TYPE_FOLDER));
        TRY(v->SetBoolValue(WPD_OBJECT_CAN_DELETE, FALSE));
        if (dev) {
            TRY(v->SetGuidValue(WPD_FUNCTIONAL_OBJECT_CATEGORY, WPD_FUNCTIONAL_CATEGORY_DEVICE));
            TRY(v->SetStringValue(WPD_DEVICE_FIRMWARE_VERSION, L"1.0"));
            TRY(v->SetStringValue(WPD_DEVICE_MANUFACTURER, L"RetroPane test"));
            TRY(v->SetStringValue(WPD_DEVICE_MODEL, L"Pretend Axim X51v"));
            TRY(v->SetStringValue(WPD_DEVICE_FRIENDLY_NAME, o.name));
            TRY(v->SetStringValue(WPD_DEVICE_SERIAL_NUMBER, L"0001"));
            TRY(v->SetStringValue(WPD_DEVICE_PROTOCOL, L"RP test: 1.00"));
            TRY(v->SetUnsignedIntegerValue(WPD_DEVICE_POWER_LEVEL, 100));
            TRY(v->SetUnsignedIntegerValue(WPD_DEVICE_POWER_SOURCE, WPD_POWER_SOURCE_EXTERNAL));
            TRY(v->SetUnsignedIntegerValue(WPD_DEVICE_TYPE, WPD_DEVICE_TYPE_PERSONAL_INFORMATION_MANAGER));
            TRY(v->SetBoolValue(WPD_DEVICE_SUPPORTS_NON_CONSUMABLE, TRUE));
        } else if (store) {
            TRY(v->SetGuidValue(WPD_FUNCTIONAL_OBJECT_CATEGORY, WPD_FUNCTIONAL_CATEGORY_STORAGE));
            TRY(v->SetUnsignedIntegerValue(WPD_STORAGE_TYPE, o.removable ? WPD_STORAGE_TYPE_REMOVABLE_RAM : WPD_STORAGE_TYPE_FIXED_RAM));
            TRY(v->SetStringValue(WPD_STORAGE_FILE_SYSTEM_TYPE, L"FAT32"));
            TRY(v->SetStringValue(WPD_STORAGE_DESCRIPTION, o.name));
            TRY(v->SetUnsignedLargeIntegerValue(WPD_STORAGE_CAPACITY, o.size));
            TRY(v->SetUnsignedLargeIntegerValue(WPD_STORAGE_FREE_SPACE_IN_BYTES, o.free));
            TRY(v->SetUnsignedIntegerValue(WPD_STORAGE_ACCESS_CAPABILITY, WPD_STORAGE_ACCESS_CAPABILITY_READ_ONLY_WITHOUT_OBJECT_DELETION));
        } else {
            TRY(v->SetStringValue(WPD_OBJECT_ORIGINAL_FILE_NAME, o.name));
        }
        return S_OK;
    }
    static HRESULT keysOf(IPortableDeviceValues* v, ComPtr<IPortableDeviceKeyCollection>& k) {
        TRY(make(CLSID_PortableDeviceKeyCollection, k));
        DWORD n; TRY(v->GetCount(&n));
        for (DWORD i = 0; i < n; i++) { PROPERTYKEY key; PROPVARIANT pv; PropVariantInit(&pv); TRY(v->GetAt(i, &key, &pv)); PropVariantClear(&pv); TRY(k->Add(key)); }
        return S_OK;
    }
    static HRESULT object(IPortableDeviceValues* in, REFPROPERTYKEY key, const Obj** o) {
        LPWSTR s; TRY(in->GetStringValue(key, &s)); *o = find(s); CoTaskMemFree(s);
        return *o ? S_OK : HRESULT_FROM_WIN32(ERROR_NOT_FOUND);
    }
    static HRESULT context(IPortableDeviceValues* in, REFPROPERTYKEY key, std::wstring& c) {
        LPWSTR s; TRY(in->GetStringValue(key, &s)); c = s; CoTaskMemFree(s); return S_OK;
    }
    static HRESULT guids(const std::vector<GUID>& g, IPortableDeviceValues* out, REFPROPERTYKEY key) {
        ComPtr<IPortableDevicePropVariantCollection> c; TRY(make(CLSID_PortableDevicePropVariantCollection, c));
        for (auto& x : g) { PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_CLSID; pv.puuid = (CLSID*)&x; TRY(c->Add(&pv)); }
        return out->SetIPortableDevicePropVariantCollectionValue(key, c.Get());
    }
    static HRESULT ids(const std::vector<std::wstring>& g, IPortableDeviceValues* out, REFPROPERTYKEY key) {
        ComPtr<IPortableDevicePropVariantCollection> c; TRY(make(CLSID_PortableDevicePropVariantCollection, c));
        for (auto& x : g) { PROPVARIANT pv; PropVariantInit(&pv); pv.vt = VT_LPWSTR; pv.pwszVal = (LPWSTR)x.c_str(); TRY(c->Add(&pv)); }
        return out->SetIPortableDevicePropVariantCollectionValue(key, c.Get());
    }

    HRESULT run(REFPROPERTYKEY cmd, IPortableDeviceValues* in, IPortableDeviceValues* out) {
        const Obj* o; std::wstring c;
        if (same(cmd, WPD_COMMAND_OBJECT_ENUMERATION_START_FIND)) {
            TRY(context(in, WPD_PROPERTY_OBJECT_ENUMERATION_PARENT_ID, c));
            std::wstring id = ctx(); finds[id] = { c, 0 };
            return out->SetStringValue(WPD_PROPERTY_OBJECT_ENUMERATION_CONTEXT, id.c_str());
        }
        if (same(cmd, WPD_COMMAND_OBJECT_ENUMERATION_FIND_NEXT)) {
            TRY(context(in, WPD_PROPERTY_OBJECT_ENUMERATION_CONTEXT, c));
            DWORD want; TRY(in->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_ENUMERATION_NUM_OBJECTS_REQUESTED, &want));
            auto f = finds.find(c); if (f == finds.end()) return E_INVALIDARG;
            std::vector<std::wstring> r;
            for (; f->second.at < ARRAYSIZE(OBJS) && r.size() < want; f->second.at++) if (f->second.parent == OBJS[f->second.at].parent) r.push_back(OBJS[f->second.at].id);
            TRY(ids(r, out, WPD_PROPERTY_OBJECT_ENUMERATION_OBJECT_IDS));
            return r.size() < want ? S_FALSE : S_OK;
        }
        if (same(cmd, WPD_COMMAND_OBJECT_ENUMERATION_END_FIND)) { TRY(context(in, WPD_PROPERTY_OBJECT_ENUMERATION_CONTEXT, c)); finds.erase(c); return S_OK; }

        if (same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_SUPPORTED) || same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_ALL) || same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET)) {
            TRY(object(in, WPD_PROPERTY_OBJECT_PROPERTIES_OBJECT_ID, &o));
            ComPtr<IPortableDeviceValues> all; TRY(make(CLSID_PortableDeviceValues, all)); TRY(props(*o, all.Get()));
            if (same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_ALL)) return out->SetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_VALUES, all.Get());
            ComPtr<IPortableDeviceKeyCollection> k;
            if (same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_SUPPORTED)) { TRY(keysOf(all.Get(), k)); return out->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_KEYS, k.Get()); }
            TRY(in->GetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_KEYS, &k));
            ComPtr<IPortableDeviceValues> some; TRY(make(CLSID_PortableDeviceValues, some));
            DWORD n; TRY(k->GetCount(&n)); HRESULT hr = S_OK;
            for (DWORD i = 0; i < n; i++) {
                PROPERTYKEY key; PROPVARIANT pv; PropVariantInit(&pv); TRY(k->GetAt(i, &key));
                if (SUCCEEDED(all->GetValue(key, &pv)) && pv.vt != VT_ERROR) TRY(some->SetValue(key, &pv));
                else { TRY(some->SetErrorValue(key, HRESULT_FROM_WIN32(ERROR_NOT_FOUND))); hr = S_FALSE; }
                PropVariantClear(&pv);
            }
            TRY(out->SetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_VALUES, some.Get()));
            return hr;
        }
        if (same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_ATTRIBUTES) || same(cmd, WPD_COMMAND_CAPABILITIES_GET_FIXED_PROPERTY_ATTRIBUTES)) {
            ComPtr<IPortableDeviceValues> a; TRY(make(CLSID_PortableDeviceValues, a));
            TRY(a->SetBoolValue(WPD_PROPERTY_ATTRIBUTE_CAN_READ, TRUE)); TRY(a->SetBoolValue(WPD_PROPERTY_ATTRIBUTE_CAN_WRITE, FALSE));
            TRY(a->SetBoolValue(WPD_PROPERTY_ATTRIBUTE_CAN_DELETE, FALSE)); TRY(a->SetBoolValue(WPD_PROPERTY_ATTRIBUTE_FAST_PROPERTY, TRUE));
            TRY(a->SetUnsignedIntegerValue(WPD_PROPERTY_ATTRIBUTE_FORM, WPD_PROPERTY_ATTRIBUTE_FORM_UNSPECIFIED));
            return out->SetIPortableDeviceValuesValue(same(cmd, WPD_COMMAND_OBJECT_PROPERTIES_GET_ATTRIBUTES) ? WPD_PROPERTY_OBJECT_PROPERTIES_PROPERTY_ATTRIBUTES : WPD_PROPERTY_CAPABILITIES_PROPERTY_ATTRIBUTES, a.Get());
        }

        if (same(cmd, WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED)) {
            TRY(object(in, WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, &o));
            ComPtr<IPortableDeviceKeyCollection> k; TRY(make(CLSID_PortableDeviceKeyCollection, k));
            if (ICON_OF(*o)) TRY(k->Add(WPD_RESOURCE_ICON));
            return out->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, k.Get());
        }
        if (same(cmd, WPD_COMMAND_OBJECT_RESOURCES_GET_ATTRIBUTES) || same(cmd, WPD_COMMAND_OBJECT_RESOURCES_OPEN)) {
            TRY(object(in, WPD_PROPERTY_OBJECT_RESOURCES_OBJECT_ID, &o));
            ComPtr<IPortableDeviceKeyCollection> k; TRY(in->GetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_KEYS, &k));
            PROPERTYKEY key; TRY(k->GetAt(0, &key)); if (!same(key, WPD_RESOURCE_ICON)) return HRESULT_FROM_WIN32(ERROR_NOT_FOUND);
            const BYTE* p; DWORD n; TRY(icon(*o, &p, &n));
            if (same(cmd, WPD_COMMAND_OBJECT_RESOURCES_OPEN)) {
                DWORD mode = STGM_READ; in->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_ACCESS_MODE, &mode);
                if (mode & (STGM_WRITE | STGM_READWRITE)) return E_ACCESSDENIED;
                std::wstring id = ctx(); reads[id] = { p, n, 0 };
                TRY(out->SetStringValue(WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, id.c_str()));
                return out->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_OPTIMAL_TRANSFER_BUFFER_SIZE, 32768);
            }
            ComPtr<IPortableDeviceValues> a; TRY(make(CLSID_PortableDeviceValues, a));
            TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_READ, TRUE)); TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_WRITE, FALSE)); TRY(a->SetBoolValue(WPD_RESOURCE_ATTRIBUTE_CAN_DELETE, FALSE));
            TRY(a->SetUnsignedLargeIntegerValue(WPD_RESOURCE_ATTRIBUTE_TOTAL_SIZE, n)); TRY(a->SetUnsignedIntegerValue(WPD_RESOURCE_ATTRIBUTE_OPTIMAL_READ_BUFFER_SIZE, 32768));
            TRY(a->SetGuidValue(WPD_RESOURCE_ATTRIBUTE_FORMAT, WPD_OBJECT_FORMAT_ICON));
            return out->SetIPortableDeviceValuesValue(WPD_PROPERTY_OBJECT_RESOURCES_RESOURCE_ATTRIBUTES, a.Get());
        }
        if (same(cmd, WPD_COMMAND_OBJECT_RESOURCES_READ)) {
            TRY(context(in, WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c));
            DWORD want; TRY(in->GetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_TO_READ, &want));
            auto r = reads.find(c); if (r == reads.end()) return E_INVALIDARG;
            DWORD n = min(want, r->second.n - r->second.at);
            TRY(out->SetBufferValue(WPD_PROPERTY_OBJECT_RESOURCES_DATA, (BYTE*)r->second.p + r->second.at, n)); r->second.at += n;
            return out->SetUnsignedIntegerValue(WPD_PROPERTY_OBJECT_RESOURCES_NUM_BYTES_READ, n);
        }
        if (same(cmd, WPD_COMMAND_OBJECT_RESOURCES_CLOSE)) { TRY(context(in, WPD_PROPERTY_OBJECT_RESOURCES_CONTEXT, c)); reads.erase(c); return S_OK; }

        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_COMMANDS)) {
            ComPtr<IPortableDeviceKeyCollection> k; TRY(make(CLSID_PortableDeviceKeyCollection, k));
            for (auto x : { &WPD_COMMAND_OBJECT_ENUMERATION_START_FIND, &WPD_COMMAND_OBJECT_ENUMERATION_FIND_NEXT, &WPD_COMMAND_OBJECT_ENUMERATION_END_FIND,
                            &WPD_COMMAND_OBJECT_PROPERTIES_GET_SUPPORTED, &WPD_COMMAND_OBJECT_PROPERTIES_GET_ATTRIBUTES, &WPD_COMMAND_OBJECT_PROPERTIES_GET, &WPD_COMMAND_OBJECT_PROPERTIES_GET_ALL,
                            &WPD_COMMAND_OBJECT_RESOURCES_GET_SUPPORTED, &WPD_COMMAND_OBJECT_RESOURCES_GET_ATTRIBUTES, &WPD_COMMAND_OBJECT_RESOURCES_OPEN, &WPD_COMMAND_OBJECT_RESOURCES_READ, &WPD_COMMAND_OBJECT_RESOURCES_CLOSE,
                            &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_COMMANDS, &WPD_COMMAND_CAPABILITIES_GET_COMMAND_OPTIONS, &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FUNCTIONAL_CATEGORIES, &WPD_COMMAND_CAPABILITIES_GET_FUNCTIONAL_OBJECTS,
                            &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_CONTENT_TYPES, &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FORMATS, &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FORMAT_PROPERTIES, &WPD_COMMAND_CAPABILITIES_GET_FIXED_PROPERTY_ATTRIBUTES,
                            &WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_EVENTS, &WPD_COMMAND_CAPABILITIES_GET_EVENT_OPTIONS, &WPD_COMMAND_COMMON_SAVE_CLIENT_INFORMATION, &WPD_COMMAND_COMMON_GET_OBJECT_IDS_FROM_PERSISTENT_UNIQUE_IDS }) TRY(k->Add(*x));
            return out->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_CAPABILITIES_SUPPORTED_COMMANDS, k.Get());
        }
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_COMMAND_OPTIONS) || same(cmd, WPD_COMMAND_CAPABILITIES_GET_EVENT_OPTIONS)) {
            ComPtr<IPortableDeviceValues> v; TRY(make(CLSID_PortableDeviceValues, v));
            return out->SetIPortableDeviceValuesValue(same(cmd, WPD_COMMAND_CAPABILITIES_GET_COMMAND_OPTIONS) ? WPD_PROPERTY_CAPABILITIES_COMMAND_OPTIONS : WPD_PROPERTY_CAPABILITIES_EVENT_OPTIONS, v.Get());
        }
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FUNCTIONAL_CATEGORIES)) return guids({ WPD_FUNCTIONAL_CATEGORY_DEVICE, WPD_FUNCTIONAL_CATEGORY_STORAGE }, out, WPD_PROPERTY_CAPABILITIES_FUNCTIONAL_CATEGORIES);
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_FUNCTIONAL_OBJECTS)) {
            GUID g; TRY(in->GetGuidValue(WPD_PROPERTY_CAPABILITIES_FUNCTIONAL_CATEGORY, &g)); std::vector<std::wstring> r;
            for (auto& x : OBJS) if ((!*x.parent && (g == WPD_FUNCTIONAL_CATEGORY_DEVICE || g == WPD_FUNCTIONAL_CATEGORY_ALL)) || (x.size && (g == WPD_FUNCTIONAL_CATEGORY_STORAGE || g == WPD_FUNCTIONAL_CATEGORY_ALL))) r.push_back(x.id);
            return ids(r, out, WPD_PROPERTY_CAPABILITIES_FUNCTIONAL_OBJECTS);
        }
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_CONTENT_TYPES)) return guids({ WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_CONTENT_TYPE_FOLDER, WPD_CONTENT_TYPE_IMAGE }, out, WPD_PROPERTY_CAPABILITIES_CONTENT_TYPES);
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FORMATS)) return guids({ WPD_OBJECT_FORMAT_PROPERTIES_ONLY, WPD_OBJECT_FORMAT_EXIF }, out, WPD_PROPERTY_CAPABILITIES_FORMATS);
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_FORMAT_PROPERTIES)) {
            ComPtr<IPortableDeviceValues> v; TRY(make(CLSID_PortableDeviceValues, v)); TRY(props(OBJS[ARRAYSIZE(OBJS) - 1], v.Get()));
            ComPtr<IPortableDeviceKeyCollection> k; TRY(keysOf(v.Get(), k)); return out->SetIPortableDeviceKeyCollectionValue(WPD_PROPERTY_CAPABILITIES_PROPERTY_KEYS, k.Get());
        }
        if (same(cmd, WPD_COMMAND_CAPABILITIES_GET_SUPPORTED_EVENTS)) return guids({}, out, WPD_PROPERTY_CAPABILITIES_SUPPORTED_EVENTS);
        if (same(cmd, WPD_COMMAND_COMMON_SAVE_CLIENT_INFORMATION)) return out->SetStringValue(WPD_PROPERTY_COMMON_CLIENT_INFORMATION_CONTEXT, ctx().c_str());
        if (same(cmd, WPD_COMMAND_COMMON_GET_OBJECT_IDS_FROM_PERSISTENT_UNIQUE_IDS)) {
            ComPtr<IPortableDevicePropVariantCollection> u; TRY(in->GetIPortableDevicePropVariantCollectionValue(WPD_PROPERTY_COMMON_PERSISTENT_UNIQUE_IDS, &u));
            DWORD n; TRY(u->GetCount(&n)); std::vector<std::wstring> r;
            for (DWORD i = 0; i < n; i++) { PROPVARIANT pv; PropVariantInit(&pv); TRY(u->GetAt(i, &pv)); const Obj* f = pv.vt == VT_LPWSTR && !wcsncmp(pv.pwszVal, L"rp-", 3) ? find(pv.pwszVal + 3) : nullptr; r.push_back(f ? f->id : L""); PropVariantClear(&pv); }
            return ids(r, out, WPD_PROPERTY_COMMON_OBJECT_IDS);
        }
        return E_NOTIMPL;
    }
public:
    HRESULT dispatch(IPortableDeviceValues* in, IPortableDeviceValues* out) {
        PROPERTYKEY cmd; TRY(in->GetGuidValue(WPD_PROPERTY_COMMON_COMMAND_CATEGORY, &cmd.fmtid)); TRY(in->GetUnsignedIntegerValue(WPD_PROPERTY_COMMON_COMMAND_ID, &cmd.pid));
        return out->SetErrorValue(WPD_PROPERTY_COMMON_HRESULT, run(cmd, in, out));
    }
};
