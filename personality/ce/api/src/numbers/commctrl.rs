//! `commctrl.dll`: the common controls.
//!
//! Names and numbers as mingw-w64 publishes them (`mingw-w64-crt/libce/commctrl.def`,
//! v3.x): facts, listed again here, sorted by name in byte order. Not from
//! Microsoft's files (docs/CLEANROOM.md 3; docs/research/legacy-layer.md 4).

/// (name, number).
#[rustfmt::skip]
pub const COMMCTRL: &[(&str, u16)] = &[
    ("?CreateToolbar@@YAPAUHWND__@@PAU1@KIHPAUHINSTANCE__@@IPBU_TBBUTTON@@H@Z",15),
    ("?DPA_Create@@YAPAU_DPA@@H@Z",50),("?DPA_DeleteAllPtrs@@YAHPAU_DPA@@@Z",61),
    ("?DPA_DeletePtr@@YAPAXPAU_DPA@@H@Z",60),("?DPA_Destroy@@YAHPAU_DPA@@@Z",31),
    ("?DPA_DestroyCallback@@YAXPAU_DPA@@P6AHPAX1@Z1@Z",56),("?DPA_GetPtr@@YAPAXPAU_DPA@@H@Z",32),
    ("?DPA_GetPtrIndex@@YAHPAU_DPA@@PAX@Z",62),("?DPA_Grow@@YAHPAU_DPA@@H@Z",54),
    ("?DPA_InsertPtr@@YAHPAU_DPA@@HPAX@Z",51),("?DPA_Search@@YAHPAU_DPA@@PAXHP6AH11J@ZJI@Z",59),
    ("?DPA_SetPtr@@YAHPAU_DPA@@HPAX@Z",53),("?DPA_Sort@@YAHPAU_DPA@@P6AHPAX1J@ZJ@Z",52),
    ("?DSA_Clone@@YAPAU_DSA@@PAU1@0@Z",46),("?DSA_Create@@YAPAU_DSA@@HH@Z",23),
    ("?DSA_DeleteAllItems@@YAHPAU_DSA@@@Z",30),("?DSA_DeleteItem@@YAHPAU_DSA@@H@Z",29),
    ("?DSA_Destroy@@YAHPAU_DSA@@@Z",24),("?DSA_DestroyCallback@@YAXPAU_DSA@@P6AHPAX1@Z1@Z",47),
    ("?DSA_EnumCallback@@YAXPAU_DSA@@P6AHPAX1@Z1@Z",48),("?DSA_GetItem@@YAHPAU_DSA@@HPAX@Z",25),
    ("?DSA_GetItemPtr@@YAPAXPAU_DSA@@H@Z",26),("?DSA_InsertItem@@YAHPAU_DSA@@HPAX@Z",27),
    ("?DSA_Search@@YAHPAU_DSA@@PAXHP6AH11J@ZJI@Z",45),("?DSA_SetItem@@YAHPAU_DSA@@HPAX@Z",28),
    ("?DSA_SetRange@@YAHPAU_DSA@@HHPAX@Z",58),("?DSA_Sort@@YAHPAU_DSA@@P6AHPAX1J@ZJ@Z",57),
    ("?DrawStatusTextW@@YAXPAUHDC__@@PBUtagRECT@@PBGI@Z",21),("CenterWindow",35),
    ("CommandBands_AddAdornments",39),("CommandBands_AddBands",37),("CommandBands_Create",36),
    ("CommandBands_GetCommandBar",38),("CommandBands_GetRestoreInformation",41),
    ("CommandBands_Show",40),("CommandBar_AddAdornments",10),("CommandBar_AddBitmap",5),
    ("CommandBar_AlignAdornments",44),("CommandBar_Create",3),("CommandBar_DrawMenuBar",43),
    ("CommandBar_GetItemWindow",11),("CommandBar_GetMenu",9),("CommandBar_Height",12),
    ("CommandBar_InsertComboBox",6),("CommandBar_InsertControl",7),("CommandBar_InsertMenubar",8),
    ("CommandBar_InsertMenubarEx",42),("CommandBar_Show",4),("CreatePropertySheetPageW",19),
    ("CreateStatusWindowW",17),("CreateToolbarEx",16),("CreateUpDownControl",14),
    ("DestroyPropertySheetPage",20),("InitCommonControls",1),("InitCommonControlsEx",2),
    ("InvertRect",22),("IsCapEditAvailable",55),("IsCommandBarMessage",13),("PropertySheetW",18),
    ("SHCreateDefaultGradient",80),("SHDrawGradient",79),("SHDrawText",81),("SHGetSysColor",77),
    ("SHGetSystemMetrics",78),("SHSetSysColors",82),("SHSetSystemMetrics",83),("Str_SetPtrW",33),
];
