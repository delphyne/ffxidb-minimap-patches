; =====================================================================
; cave.asm -- square-minimap code cave for FFXIDB.dll 1.2.3.14
;
; Assembled by patch_ffxidb.py with NASM (-f bin) at the load address of a
; new RWX section appended to the DLL. The patcher passes the section's VA and
; all engine addresses on the command line via -D, and reads the symbol map so
; it can wire the in-place hooks to the labels below.
;
; Calling conventions of the engine helpers (recovered in decompiled/):
;   FUN_settings_node (0x10014600) __thiscall(ecx=settings tree, &std::string key) -> node* (ret 4)
;                     the tree is *(this+0x230)+0xb8, NOT the plugin object (stock
;                     does `mov ecx,[esi+0x230]; add ecx,0xb8` before every call)
;   FUN_get_bool      (0x100262d0) __thiscall(ecx=node) -> al               (ret 0)
;   FUN_set_bool      (0x10026170) __thiscall(ecx=node, &bool value)        (ret 4)
;   FUN_str_eq        (0x10008ac0) ecx=data, edx=len, cdecl(ptr, len) -> al (caller cleans 8)
;   FUN_sprite_create (0x100675a0) cdecl(out*, device, factory, decoder)    (caller cleans 0x10)
;   FUN_sprite_store  (0x100677e0) __thiscall(ecx=dest_sprite, &tmp_sprite)  (ret 4)
;
; `this` object fields:  +0x210 texture factory {[0]=factory,[8]=device,vtbl+0x38/+0x40}
;                        +0xdc  circular mask sprite   +0x108 ring frame sprite
;                        +0x238 "map loaded" byte      +0x383 square flag (added here)
;
; The DLL is NOT loaded at its preferred base 0x10000000 in practice (polhook
; and every Windower plugin prefer that address), so the patcher finds every
; absolute dword in this section by assembling it twice and emits .reloc
; entries for them. Plain `mov eax, label` / `push label` / `[label]` operands
; are therefore fine; anything cleverer (16-bit or split addresses) is not.
; Addresses *inside the stock image* (engine functions, return addresses, the
; Consolas font object) must be written as STOCK(offset): the patcher assembles
; once more with IMAGE_BASE shifted to find those references and relocate them
; too.  A bare 0x10xxxxxx literal used as data would silently break.
; =====================================================================

bits 32
org CAVE_VA

; ---- engine entry points (IMAGE_BASE passed via -D; see note above) ----
%define STOCK(off) (IMAGE_BASE + (off))
%define FUN_settings_node STOCK(0x014600)
%define FUN_get_bool      STOCK(0x0262d0)
%define FUN_set_bool      STOCK(0x026170)
%define FUN_str_eq        STOCK(0x008ac0)
%define FUN_sprite_create STOCK(0x0675a0)
%define FUN_sprite_store  STOCK(0x0677e0)
%define FUN_map_coords    STOCK(0x022620)   ; thiscall(ecx=core+0x10, float out[2], entity) ret 8
%define FUN_save_all      STOCK(0x0238d0)   ; thiscall(ecx=settings tree): rewrite settings/FFXIDB.xml from the tree
%define FUN_xml_elem_ctor STOCK(0x075e70)   ; thiscall(ecx=temp, const char* name) TiXmlElement stack temp -> eax=temp
%define FUN_xml_comment_ctor STOCK(0x013990) ; thiscall(ecx=temp, const char* text) TiXmlCOMMENT stack temp -> eax=temp
                                            ; (there is no TiXmlText ctor in the image: the stock save builds the
                                            ; text temp inline; co_xml_add_text re-types the comment temp instead)
%define FUN_xml_insert    STOCK(0x076110)   ; thiscall(ecx=parent, const TiXmlNode* temp) InsertEndChild (clones) -> eax=node
%define FUN_xml_elem_dtor STOCK(0x075910)   ; thiscall(ecx=temp)       ~TiXmlElement body
%define FUN_xml_attr_dtor STOCK(0x03aa70)   ; thiscall(ecx=temp+0x40)  ~TiXmlAttributeSet
%define FUN_xml_node_dtor STOCK(0x0761e0)   ; thiscall(ecx=temp)       ~TiXmlNode
%define VT_XML_ELEM       STOCK(0x0b7294)   ; TiXmlElement vftable (stored before destroying a temp, as the stock does)
%define VT_XML_TEXT       STOCK(0x0b001c)   ; TiXmlText vftable (0x0b018c is TiXmlComment's)
%define XML_TYPE_TEXT     4                 ; TiXmlNode::NodeType at +0x14 (1 element, 2 comment, 4 text)
%define STR_CONSOLAS      STOCK(0x0ad074)   ; "Consolas" (stock .rdata, first entry of the engine font list)
%define STR_ARIAL         STOCK(0x0ad080)   ; "Arial"    (its fallback)
%define IAT_GetModuleHandleW STOCK(0x0840ac) ; kernel32!GetModuleHandleW import slot (stdcall, 1 arg)
%define IAT_GetProcAddress   STOCK(0x0840b0) ; kernel32!GetProcAddress import slot (stdcall, 2 args)
%define LC_CTX_RVA        0x1ca420          ; LuaCore.dll: its context object pointer (get_info reads
                                            ; menu_open from [[ctx+0x38]+0x74]; see "coords mem")

; ---- object field offsets ----
%define FLD_FACT   0x210
%define FLD_MASK   0x0dc
%define FLD_FRAME  0x108
%define FLD_LOADED 0x238          ; 'map loaded' byte, stored unconditionally
%define FLD_FLAG   0x383
%define FLD_CORE   0x230          ; core/render context pointer
%define FLD_MOUSEX 0x0bc          ; last pointer X (float, screen px): MouseImpl stores every event here
%define FLD_MOUSEY 0x0c0          ; last pointer Y (float); the stock hover label is placed from these
%define FLD_UISCALE 0x0c4         ; back-buffer px per UI unit (Windower uiscale), set in LoadMapForZone; ppu = Scale * this
%define SETTINGS_OFF 0xb8         ; settings tree inside the core context

; ---- Hook.dll text element internals (docs/plugin-internals.md, "Hook.dll text
; elements").  Hook.dll is relocated like everything else, so its base is
; recovered at run time from the element's vtable pointer; the RVAs below are
; for the Hook.dll that ships with this Windower (md5 ff0f1df1...).  The
; engine draws every text element BEFORE the plugins' OnRender, so a box over
; the map would be painted over by RenderImpl; co_render therefore runs the
; element's own update + draw routines itself at the tail of RenderImpl and
; clears the flag the engine's draw pass checks, so the engine never draws it.
%define HK_VTBL_TEXT   0x1861c4   ; text element vtable (SetText, SetVisible, ...)
%define HK_SETLOC_RVA  0x077fd0   ; vtbl+0x28 SetLocation -- version guard
%define HK_TEXT_UPDATE 0x0789b0   ; thiscall(ecx=el): if dirty, re-rasterize / rebuild vertices
%define HK_TEXT_DRAW   0x0796e0   ; thiscall(ecx=el): draw background + text (needs +0xe2 && +0x1c)
%define EL_DRAWVIS     0xe2       ; byte: visibility as seen by the draw pass (copied from +0x30 by update)

; ---- FFXiMain.dll menu system (found 2026-10-21 from a live image dump; see
; docs/plugin-internals.md "FFXiMain menus").  All RVAs; the base comes from
; GetModuleHandleW and the guard bytes must match or the feature stays off.
%define FFX_MGR_RVA    0x621838   ; menu manager singleton: +0 list head node, +0x54 focused menu
%define FFX_NAME_RVA   0x35d2c0   ; "menu    mapframe" (16 bytes): the full-screen map window
%define FFX_GUARD_RVA  0x0b25b4   ; map code: 68 <name VA> B9 <mgr VA> E8 ... (push name; mov ecx,mgr; call Show)
%define MNODE_NEXT     0x00       ; list node: next
%define MNODE_ITEM     0x10       ; list node: menu object
%define MNODE_DEAD     0x14       ; list node: byte, skip when set
%define MENU_STATE     0x10       ; menu object: dword, 0xe = closed/dead
%define MENU_HDR       0x04       ; menu object: header pointer
%define MENU_FLAGS     0x34
%define MENU_VIS       0x6e       ; byte: 0 while the window is shown (debug only)
%define MHDR_NAME      0x46       ; header: 16-byte padded name

; ---- coordinate overlay settings ----
%define CO_NKEYS    15                   ; entries in co_key_tab (show-all / save loops)
%define CO_VA_BOTTOM 0                   ; VAlign values (g_co_va; index into co_va_names)
%define CO_VA_TOP    1
%define CO_VA_CENTER 2
%define CO_HA_CENTER 0                   ; HAlign values (g_co_ha; index into co_ha_names)
%define CO_HA_LEFT   1
%define CO_HA_RIGHT  2

; ---- return addresses (continue original code) ----
%define R_dotclip   STOCK(0x06f268)      ; after the distance/radius compare setup
%define R_cmd_orig  STOCK(0x070a5a)      ; original "unknown subcommand" handler body
%define R_cmd_done  STOCK(0x070b64)      ; dispatcher success epilogue (sets al=1, returns)
%define R_load_next STOCK(0x03b51d)      ; settings loader: advance to the next sibling node
%define R_load_cont STOCK(0x03b3f6)      ; settings loader: continue with the element's first child (ecx)

; =====================================================================
;  cave_apply -- called from FfxiDB::ApplySettings (hook at 0x10072479).
;  Reads the "Square" bool from the settings tree into this+0x383, then
;  re-runs the two displaced instructions and returns.  esi = this, ebp
;  = ApplySettings frame (both preserved across the call).
; =====================================================================
cave_apply:
    sub     esp, 0x1c                 ; scratch std::string "Square"
    mov     eax, [sq_key]             ; "Squa"
    mov     [esp], eax
    mov     eax, [sq_key+4]           ; "re\0\0"
    mov     [esp+4], eax
    xor     eax, eax
    mov     [esp+8], eax
    mov     [esp+0xc], eax
    mov     dword [esp+0x10], 6       ; size
    mov     dword [esp+0x14], 0xf     ; capacity (SSO)
    lea     eax, [esp]
    push    eax                       ; &key
    mov     ecx, [esi+FLD_CORE]       ; settings tree = *(this+0x230)+0xb8
    add     ecx, SETTINGS_OFF
    call    FUN_settings_node         ; -> eax = node (callee pops &key)
    mov     ecx, eax
    call    FUN_get_bool              ; -> al
    mov     [esi+FLD_FLAG], al
    add     esp, 0x1c
    call    co_style                  ; push the overlay appearance (set by the settings loader hook)
    mov     eax, [ebp-0x14]           ; displaced: mov eax,[ebp-0x14]
    cmp     eax, 0xf                  ; displaced: cmp eax,0xf
    ret

; =====================================================================
;  cave_command -- jumped to from the dispatcher's "nothing matched"
;  fallthrough (hook at 0x10070a54).  If the first token is "square" or
;  "sq", toggle this+0x383, persist it, and return handled; otherwise run
;  the original unknown-command handler.  ebp = dispatcher frame.
; =====================================================================
cave_command:
    mov     edi, [ebp-0x34]           ; &tokens vector
    mov     edi, [edi]                ; first token (std::string*)
    call    tok_ptr                   ; eax = token data, edx = token len
    mov     ecx, eax
    push    6
    push    str_square
    call    FUN_str_eq
    add     esp, 8
    test    al, al
    jnz     .toggle
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    call    tok_ptr
    mov     ecx, eax
    push    2
    push    str_sq
    call    FUN_str_eq
    add     esp, 8
    test    al, al
    jnz     .toggle
    ; "coords" / "co" -> toggle the overlay
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    call    tok_ptr
    mov     ecx, eax
    push    6
    push    str_coords
    call    FUN_str_eq
    add     esp, 8
    test    al, al
    jnz     .co_cmd
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    call    tok_ptr
    mov     ecx, eax
    push    2
    push    str_co
    call    FUN_str_eq
    add     esp, 8
    test    al, al
    jnz     .co_cmd
    ; not ours: reproduce the two displaced instructions, resume original
    mov     edi, [ebp-0x34]
    lea     esi, [ebp-0x40]
    jmp     R_cmd_orig
.co_cmd:
    ; //ffxidb coords                      -> show every setting
    ; //ffxidb coords <setting>            -> show one
    ; //ffxidb coords <setting> <value...> -> set, restyle, save
    mov     eax, [ebp-0x2c]           ; this (for chat output)
    mov     [g_co_this], eax
    cmp     dword [ebp-0x30], 1       ; token count
    jbe     .co_show_all
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    add     edi, 0x18                 ; token[1] = setting name
    call    tok_ptr                   ; eax=ptr, edx=len
    mov     ecx, edx
    call    co_find_key               ; eax = index or -1
    test    eax, eax
    js      .co_unknown
    mov     [g_co_ki], eax
    cmp     dword [ebp-0x30], 2
    je      .co_show_one
    call    co_join                   ; tokens[2..] -> g_co_join, ecx=len
    mov     esi, g_co_join
    mov     eax, [g_co_ki]
    call    co_set_idx                ; eax = 0 ok / 2 bad value
    test    eax, eax
    jnz     .co_bad
    call    co_style                  ; apply immediately if the element exists
    mov     esi, [ebp-0x2c]
    mov     ecx, [esi+FLD_CORE]
    add     ecx, SETTINGS_OFF
    call    FUN_save_all              ; rewrite the settings file (cave_save adds <Coords>)
.co_show_one:
    mov     eax, [g_co_ki]
    call    co_show_line
    jmp     R_cmd_done
.co_show_all:
    mov     eax, msg_hdr
    call    co_print
    mov     dword [g_co_i], 0
.co_sa:
    mov     eax, [g_co_i]
    call    co_show_line
    inc     dword [g_co_i]
    cmp     dword [g_co_i], CO_NKEYS
    jb      .co_sa
    jmp     R_cmd_done
.co_unknown:
    ; not a setting: "debug" dumps the overlay state, "hook [on|off]" toggles
    ; the on-top draw (off = let the engine draw it, under the map)
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    add     edi, 0x18
    call    tok_ptr                   ; eax=ptr, edx=len
    mov     esi, eax
    cmp     edx, 5
    jne     .co_nk1
    mov     edi, s_debug
    mov     ecx, 5
    call    co_ieq
    test    al, al
    jnz     .co_debug
.co_nk1:
    cmp     edx, 4
    jne     .co_nk2
    mov     edi, s_hook
    mov     ecx, 4
    call    co_ieq
    test    al, al
    jnz     .co_hook
.co_nk2:
    cmp     edx, 3
    jne     .co_nk3
    mov     edi, s_mem
    mov     ecx, 3
    call    co_ieq
    test    al, al
    jnz     .co_mem
.co_nk3:
    cmp     edx, 4
    jne     .co_nk4
    mov     edi, s_find
    mov     ecx, 4
    call    co_ieq
    test    al, al
    jnz     .co_find
    mov     edi, s_ptrs
    mov     ecx, 4
    call    co_ieq
    test    al, al
    jnz     .co_ptrs
.co_nk4:
    cmp     edx, 7
    jne     .co_nk5
    mov     edi, s_dumpimg
    mov     ecx, 7
    call    co_ieq
    test    al, al
    jnz     .co_dumpimg
    cmp     edx, 6
    jne     .co_nk5
    mov     edi, s_mapcal
    mov     ecx, 6
    call    co_ieq
    test    al, al
    jnz     .co_mapcal
.co_nk5:
    mov     eax, msg_unknown
    call    co_print
    jmp     R_cmd_done
.co_mapcal:
    call    co_mapcal                 ; "coords mapcal [<L-N>|reset]": calibrate the full-screen map rect
    jmp     R_cmd_done
.co_mem:
    cmp     dword [ebp-0x30], 2
    jbe     .co_mem_now
    call    co_join                   ; "mem <frames>" or "mem #hexaddr"
    mov     esi, g_co_join
    cmp     byte [esi], '#'
    je      .co_mem_addr
    cmp     word [esi], '0x'
    je      .co_mem_addr
    mov     eax, esi
    call    co_parse_int
    test    eax, eax
    js      .co_bad
    mov     [g_co_memdelay], eax      ; dump from the render loop that many frames later
    mov     eax, msg_mem_armed
    call    co_print
    jmp     R_cmd_done
.co_mem_addr:
    call    co_parse_hex              ; esi, ecx -> eax
    cmp     byte [g_co_ok], 0
    je      .co_bad
    mov     [g_co_m3], eax
    call    co_memdump_at             ; dump 0x100 bytes at that address
    jmp     R_cmd_done
.co_mem_now:
    call    co_memdump
    jmp     R_cmd_done
.co_find:
    call    co_find                   ; scan readable memory for "menu    "
    jmp     R_cmd_done
.co_dumpimg:
    call    co_dumpimg                ; write FFXiMain's live image to C:\ffximain_dump.bin
    jmp     R_cmd_done
.co_ptrs:
    cmp     dword [ebp-0x30], 2
    jbe     .co_bad
    call    co_join
    mov     esi, g_co_join
    call    co_parse_hex
    cmp     byte [g_co_ok], 0
    je      .co_bad
    mov     [g_co_m3], eax
    call    co_ptrs                   ; scan FFXiMain's image for pointers near that address
    jmp     R_cmd_done
.co_hook:
    cmp     dword [ebp-0x30], 2
    jbe     .co_hook_tog
    call    co_join                   ; -> g_co_join, ecx=len
    mov     esi, g_co_join
    call    co_parse_bool             ; eax = 1 / 0 / -1
    test    eax, eax
    js      .co_bad
    mov     [g_co_hook_on], al
    jmp     .co_hook_show
.co_hook_tog:
    xor     byte [g_co_hook_on], 1
.co_hook_show:
    mov     eax, msg_hook_on
    cmp     byte [g_co_hook_on], 0
    jne     .co_hook_pr
    mov     eax, msg_hook_off
.co_hook_pr:
    call    co_print
    jmp     R_cmd_done
.co_debug:
    call    co_debug
    jmp     R_cmd_done
.co_bad:
    mov     eax, msg_bad
    call    co_print
    jmp     R_cmd_done
.toggle:
    mov     esi, [ebp-0x2c]           ; this
    xor     byte [esi+FLD_FLAG], 1
    sub     esp, 0x1c                 ; std::string "Square"
    mov     eax, [sq_key]
    mov     [esp], eax
    mov     eax, [sq_key+4]
    mov     [esp+4], eax
    xor     eax, eax
    mov     [esp+8], eax
    mov     [esp+0xc], eax
    mov     dword [esp+0x10], 6
    mov     dword [esp+0x14], 0xf
    lea     eax, [esp]
    push    eax
    mov     ecx, [esi+FLD_CORE]       ; settings tree = *(this+0x230)+0xb8
    add     ecx, SETTINGS_OFF
    call    FUN_settings_node         ; -> node
    mov     ecx, eax                  ; node
    lea     eax, [esi+FLD_FLAG]       ; &flag (new value)
    push    eax
    call    FUN_set_bool              ; persist (callee pops &flag)
    add     esp, 0x1c
    jmp     R_cmd_done                ; epilogue sets al=1 and returns

; token data ptr -> eax, length -> edx ; edi = std::string*
tok_ptr:
    mov     eax, edi
    cmp     dword [edi+0x14], 0xf     ; capacity > 15 -> heap buffer
    jbe     .sso
    mov     eax, [edi]
.sso:
    mov     edx, [edi+0x10]           ; length
    ret

; =====================================================================
;  cave_loadtex -- called from the tail of LoadMapForZone (hook at
;  0x10073ced, the unconditional `mov byte [esi+0x238],1`; the +0x239
;  store 0x33 bytes later is guarded by player-entity checks that fail on
;  the first load, which left the sprites and overlay never created).
;  Builds the square frame and mask sprites from the PNG bytes embedded
;  below and (re)creates the overlay element, then runs the displaced
;  instruction.  Runs on every map load; esi = this, edx/edi live.
; =====================================================================
cave_loadtex:
    pushad
    ; (No reset of the square flag here: ApplySettings runs from
    ; OnSettingsLoaded before anything is drawn and sets it from the file; an
    ; earlier first-load reset undid that value on //load, so a reloaded
    ; plugin came up round until the next zone.)
    ; --- square frame -> sprite_frame ---
    mov     edi, [esi+FLD_FACT]
    mov     eax, png_frame
    mov     ecx, png_frame_len
    call    make_sprite               ; fills tmp_sprite
    mov     ecx, sprite_frame
    push    tmp_sprite
    call    FUN_sprite_store
    ; --- square mask -> sprite_mask ---
    mov     edi, [esi+FLD_FACT]
    mov     eax, png_mask
    mov     ecx, png_mask_len
    call    make_sprite
    mov     ecx, sprite_mask
    push    tmp_sprite
    call    FUN_sprite_store
    call    co_create                 ; create/refresh the coordinate overlay element
    popad
    mov     byte [esi+FLD_LOADED], 1  ; displaced instruction
    ret

; make_sprite(edi=factory-holder, eax=png ptr, ecx=png len) -> tmp_sprite
; Mirrors the proven in-memory decode path used for resources 101-106.
make_sprite:
    push    ebp
    mov     ebp, esp
    sub     esp, 0x10
    mov     [ebp-8], eax              ; png ptr
    mov     [ebp-0xc], ecx            ; png len
    mov     dword [ebp-4], 0          ; decoder = null
    lea     eax, [ebp-4]
    mov     edx, [edi]                ; factory
    push    eax                       ; &decoder
    push    edx                       ; factory
    mov     ecx, [edx]                ; factory vtable
    call    [ecx+0x38]                ; create decoder (stdcall)
    mov     ecx, [ebp-4]              ; decoder
    push    dword [ebp-0xc]           ; size
    push    dword [ebp-8]             ; ptr
    mov     eax, [ecx]
    push    ecx                       ; decoder (this)
    call    [eax+0x40]                ; init decoder from memory (stdcall)
    push    dword [ebp-4]             ; decoder   (param4)
    push    dword [edi]               ; factory   (param3)
    push    dword [edi+8]             ; device    (param2)
    push    tmp_sprite                ; out       (param1)
    call    FUN_sprite_create
    add     esp, 0x10
    mov     eax, [ebp-4]              ; release decoder
    test    eax, eax
    jz      .done
    mov     edx, [eax]
    push    eax
    call    [edx+8]
.done:
    mov     esp, ebp
    pop     ebp
    ret

; =====================================================================
;  tramp_mask / tramp_frame -- replace the SetTexture `push [esi+field]`
;  at the map-mask bind (0x100710b9) and ring-frame bind (0x1007133b).
;  Push the square sprite's texture when the flag is set, else the
;  original.  Entered by `call`; only eax is clobbered (dead here).
; =====================================================================
tramp_mask:
    test    byte [esi+FLD_FLAG], 1
    jz      .round
    mov     eax, [sprite_mask]        ; square mask texture (sprite dword0)
    jmp     .emit
.round:
    mov     eax, [esi+FLD_MASK]
.emit:
    xchg    eax, [esp]                ; leave texture where the push belongs
    jmp     eax                       ; return to site+6

tramp_frame:
    test    byte [esi+FLD_FLAG], 1
    jz      .round
    mov     eax, [sprite_frame]
    jmp     .emit
.round:
    mov     eax, [esi+FLD_FRAME]
.emit:
    xchg    eax, [esp]
    jmp     eax

; =====================================================================
;  cave_dotclip -- jumped to from the entity-dot clip test (hook at
;  0x1006f23c).  Stores the radius, then computes either Euclidean
;  distance (round) or Chebyshev distance (square) into xmm0 before the
;  original compare at R_dotclip.  esp unchanged; edi = this.
;  On entry: xmm0 = radius (single), xmm1 = dy, xmm2 = dx.
; =====================================================================
cave_dotclip:
    cvtps2pd xmm0, xmm0               ; displaced: radius -> double
    movsd    [esp+0x50], xmm0         ; displaced: store radius
    test     byte [edi+FLD_FLAG], 1
    jnz      .square
    mulss    xmm1, xmm1               ; dy^2
    mulss    xmm2, xmm2               ; dx^2
    addss    xmm1, xmm2
    cvtps2pd xmm0, xmm1
    sqrtsd   xmm0, xmm0               ; |(dx,dy)|
    jmp      R_dotclip
.square:
    andps    xmm1, [abs_mask]         ; |dy|
    andps    xmm2, [abs_mask]         ; |dx|
    maxss    xmm1, xmm2               ; chebyshev metric
    cvtss2sd xmm0, xmm1
    jmp      R_dotclip

; =====================================================================
;  COORDINATE OVERLAY (slice 1)
;
;  A retained text element "__FFXIDB_COORDS__" showing "(x, y) F-7" below
;  the minimap, toggled by the `Coords` setting / `//ffxidb coords`.  The
;  text-element methods take the element as the last pushed arg (stdcall):
;     vtbl 0x00 SetText(el, char*)       vtbl 0x04 SetVisible(el, int)
;     vtbl 0x08 SetFont(el, 2, &str)     vtbl 0x10 SetSize(el, float)
;     vtbl 0x14 SetWeight(el, int)       vtbl 0x18 SetColor(el, a,r,g,b)
;     vtbl 0x28 SetPosition(el, float x, float y)   (by value!)
;     vtbl 0x34 GetSize(el, float* w, float* h)     (out-params; the stock
;               label drawer zeroes two locals, calls this, then places the
;               label at mouse - (w/2, h) via 0x28)
;  The text manager is reached via *(this+0x230); the device is this+0xd8.
;
;  GRID (calibrated 2026-10-21 against Windower's get_map_data/get_position
;  sweep in Lower Jeuno, see tools/gridcal): the numbers are the player's
;  map-space coords from the plugin's own entity transform (FUN_map_coords:
;  scale*world/5 - offset = pixels on the 512px zone map image; identical to
;  Windower's px/py). The client's grid is 32px cells whose origin is 16px in
;  from the image edge, truncated toward zero:
;      letter = 'A' + trunc((px - 16) / 32)     number = trunc((py - 16) / 32) + 1
; =====================================================================
; SetFont(element, count, const char** names): the stock label passes 2 and
; the engine's static list {"Consolas", "Arial", 0, 0} at 100c5b60. The
; overlay keeps its own list (g_co_fontlist) so the Font setting can replace
; the first entry while keeping Arial as the fallback.
%define CO_CELL     32                   ; grid cell size (px on the 512px map)
%define CO_ORIGIN   16                   ; grid origin offset from the image edge

; co_create -- create + configure the element (called from cave_loadtex). esi=this
co_create:
    mov     eax, [esi+0x230]
    mov     eax, [eax+4]                 ; text service
    push    eax
    mov     eax, [eax]
    call    [eax+0x10]                   ; -> text collection
    push    co_name
    push    eax
    mov     ecx, [eax]
    call    [ecx]                        ; GetOrCreate("__FFXIDB_COORDS__") -> element
    mov     [g_co_label], eax
    call    co_hook_resolve              ; g_co_hk_update / g_co_hk_draw (0 if Hook.dll differs)
    mov     eax, [g_co_label]
    push    400
    push    eax
    mov     edx, [eax]
    call    [edx+0x14]                   ; SetWeight (normal)
    call    co_style                     ; font, size, colours, background
    ret

; co_hook_resolve -- eax = element.  Hook.dll's base = vtable - HK_VTBL_TEXT;
; accepted only when the SetLocation slot lands where this Hook.dll has it.
; On a mismatch both pointers stay 0 and co_render leaves the drawing to the
; engine (the overlay then shows only outside the map).
co_hook_resolve:
    mov     dword [g_co_hk_update], 0
    mov     dword [g_co_hk_draw], 0
    test    eax, eax
    jz      .r
    mov     edx, [eax]                   ; vtable
    mov     ecx, edx
    sub     ecx, HK_VTBL_TEXT            ; candidate Hook.dll base
    mov     eax, [edx+0x28]              ; SetLocation
    sub     eax, ecx
    cmp     eax, HK_SETLOC_RVA
    jne     .r
    lea     eax, [ecx+HK_TEXT_UPDATE]
    mov     [g_co_hk_update], eax
    lea     eax, [ecx+HK_TEXT_DRAW]
    mov     [g_co_hk_draw], eax
.r:
    ret

; co_style -- push the current appearance (g_co_fontlist, g_co_size, g_co_fg,
; g_co_bg, co_pad) to the element.  Called from co_create and, when the element
; already exists, from co_read_style (settings reload).  The background box is
; the engine's own text-object background (what the Lua texts library calls
; bg_color / bg_visible / bg_border): the engine draws it together with the
; text, so it layers correctly, whereas a quad drawn from RenderImpl lands ON
; TOP of the text (the engine draws text elements before plugin OnRender).
; Slots from LuaCore.dll's windower.text bindings (docs/plugin-internals.md).
co_style:
    mov     eax, [g_co_label]
    test    eax, eax
    jz      .ret
    push    g_co_fontlist
    push    2
    push    eax
    mov     edx, [eax]
    call    [edx+0x08]                   ; SetFont(2, names)
    mov     eax, [g_co_label]
    push    dword [g_co_size]
    push    eax
    mov     edx, [eax]
    call    [edx+0x10]                   ; SetFontSize(float)
    movzx   eax, byte [g_co_fg+0]        ; b
    push    eax
    movzx   eax, byte [g_co_fg+1]        ; g
    push    eax
    movzx   eax, byte [g_co_fg+2]        ; r
    push    eax
    movzx   eax, byte [g_co_fg+3]        ; a
    push    eax
    mov     eax, [g_co_label]
    push    eax
    mov     edx, [eax]
    call    [edx+0x18]                   ; SetColor(a, r, g, b)
    movzx   eax, byte [g_co_bg+0]        ; b
    push    eax
    movzx   eax, byte [g_co_bg+1]        ; g
    push    eax
    movzx   eax, byte [g_co_bg+2]        ; r
    push    eax
    movzx   eax, byte [g_co_bg+3]        ; a
    push    eax
    mov     eax, [g_co_label]
    push    eax
    mov     edx, [eax]
    call    [edx+0x38]                   ; SetBgColor(a, r, g, b)
    mov     eax, [g_co_label]
    push    dword [co_pad]
    push    eax
    mov     edx, [eax]
    call    [edx+0x50]                   ; SetBgBorderSize(float)
    mov     eax, [g_co_label]
    push    1
    push    eax
    mov     edx, [eax]
    call    [edx+0x3c]                   ; SetBgVisible(1)
.ret:
    ret

; co_parse_color -- eax=char*, ecx=len, edx=default -> eax=ARGB.
; Accepts "#AARRGGBB" / "AARRGGBB" / "#RRGGBB" / "RRGGBB"; anything else -> default.
co_parse_color:
    push    ebx
    push    esi
    push    edi
    mov     esi, eax
    mov     edi, edx
    test    ecx, ecx
    jz      .fail
    cmp     byte [esi], '#'
    jne     .nohash
    inc     esi
    dec     ecx
.nohash:
    xor     ebx, ebx
    cmp     ecx, 8
    je      .loop
    cmp     ecx, 6
    jne     .fail
    mov     ebx, 0xff                    ; implicit alpha for RRGGBB
.loop:
    movzx   eax, byte [esi]
    inc     esi
    sub     al, '0'
    cmp     al, 9
    jbe     .digit
    sub     al, 'A' - '0'
    cmp     al, 5
    jbe     .letter
    sub     al, 'a' - 'A'
    cmp     al, 5
    ja      .fail
.letter:
    add     al, 10
.digit:
    shl     ebx, 4
    or      ebx, eax
    dec     ecx
    jnz     .loop
    mov     eax, ebx
    mov     byte [g_co_ok], 1
    jmp     .done
.fail:
    mov     eax, edi
    mov     byte [g_co_ok], 0
.done:
    pop     edi
    pop     esi
    pop     ebx
    ret

; co_parse_int -- eax=char*, ecx=len -> eax = non-negative integer, or -1 when
; the string is empty, starts with '-', has no leading digit, or exceeds 16383.
; Parsing stops at the first non-digit, so trailing whitespace is tolerated.
co_parse_int:
    push    esi
    push    ebx
    mov     esi, eax
    xor     ebx, ebx
    test    ecx, ecx
    jz      .auto
    movzx   eax, byte [esi]
    sub     eax, '0'
    cmp     eax, 9
    ja      .auto                        ; no leading digit (covers '-')
.loop:
    imul    ebx, ebx, 10
    add     ebx, eax
    cmp     ebx, 16383
    ja      .auto
    inc     esi
    dec     ecx
    jz      .ok
    movzx   eax, byte [esi]
    sub     eax, '0'
    cmp     eax, 9
    jbe     .loop
.ok:
    mov     eax, ebx
    jmp     .ret
.auto:
    mov     eax, -1
.ret:
    pop     ebx
    pop     esi
    ret


; =====================================================================
;  Coords settings block: <Coords><Enabled/><Font/><FontSize/><TextColor/>
;  <BackgroundColor/><X/><Y/><VAlign/><HAlign/><HideOnMap/><FollowOnMap/><MapX/><MapY/><MapW/><MapH/></Coords> nested under <global> (or a character
;  section).  The stock settings tree is flat and its loader skips elements
;  without a text child, so the block is read by co_load_hook (hooked into
;  WindowerPlugin::LoadSettingsFile's section loader) straight into the
;  g_co_* globals, and written back by cave_save (hooked into the full
;  settings rewrite, FUN_100238d0) with the plugin's own TinyXML.
; =====================================================================

; co_load_hook -- jumped to from the section loader at 0x1003b3eb, where
; edi = the child TiXmlElement and esi = the child node.  "Coords" elements
; are consumed here (never reach the flat tree); everything else re-runs the
; displaced instructions and resumes.
co_load_hook:
    push    edi
    push    esi                       ; esi = current node, needed by both exits
    mov     eax, edi
    call    co_node_name              ; eax=name, ecx=len
    cmp     ecx, 6
    jne     .not
    mov     esi, eax
    mov     edi, kd_coords
    call    co_ieq
    test    al, al
    jz      .not
    pop     esi
    pop     edi
    pushad
    call    co_load_block
    popad
    mov     dword [ebp-0x34], 0       ; drop a pending comment (it belongs to the flat tree)
    jmp     R_load_next
.not:
    pop     esi
    pop     edi
    mov     ecx, [edi+0x18]           ; displaced: first child
    test    ecx, ecx                  ; displaced
    jz      R_load_next               ; displaced: no child -> next sibling
    jmp     R_load_cont

; co_load_block -- edi = <Coords> element. Each child element whose name is a
; known setting is applied through co_set_idx; a bare text child (the old flat
; <Coords>true</Coords>) is treated as Enabled.
co_load_block:
    mov     esi, [edi+0x18]
.loop:
    test    esi, esi
    jz      .done
    mov     eax, [esi+0x14]           ; TiXmlNode type
    cmp     eax, 4                    ; TEXT
    je      .text
    cmp     eax, 1                    ; ELEMENT
    jne     .next
    mov     eax, esi
    call    co_node_name
    call    co_find_key               ; eax = index or -1
    js      .next
    push    eax
    mov     ecx, [esi+0x18]           ; value = first child if it is text
    xor     edx, edx
    mov     eax, g_co_empty
    test    ecx, ecx
    jz      .have
    cmp     dword [ecx+0x14], 4
    jne     .have
    mov     eax, ecx
    call    co_node_name              ; eax=ptr, ecx=len
    mov     edx, ecx
.have:
    mov     ecx, edx
    pop     edx
    push    esi
    mov     esi, eax
    mov     eax, edx
    call    co_set_idx                ; invalid file values are ignored
    pop     esi
    jmp     .next
.text:
    mov     eax, esi
    call    co_node_name
    push    esi
    mov     esi, eax
    xor     eax, eax                  ; index 0 = Enabled
    call    co_set_idx
    pop     esi
.next:
    mov     esi, [esi+0x3c]
    jmp     .loop
.done:
    ret

; co_node_name -- eax=TiXmlNode -> eax=value C string, ecx=length (the
; std::string at node+0x20: SSO buffer or heap pointer, size at +0x30).
co_node_name:
    lea     edx, [eax+0x20]
    mov     ecx, [eax+0x30]
    cmp     dword [eax+0x34], 0xf
    jbe     .sso
    mov     edx, [edx]
.sso:
    mov     eax, edx
    ret

; co_ieq -- esi=string A, edi=string B, ecx=length -> al=1 when equal ignoring
; ASCII case.  Preserves esi/edi/ecx.
co_ieq:
    push    esi
    push    edi
    push    ecx
    push    ebx
.l:
    test    ecx, ecx
    jz      .eq
    mov     al, [esi]
    mov     bl, [edi]
    cmp     al, 'A'
    jb      .a1
    cmp     al, 'Z'
    ja      .a1
    add     al, 0x20
.a1:
    cmp     bl, 'A'
    jb      .b1
    cmp     bl, 'Z'
    ja      .b1
    add     bl, 0x20
.b1:
    cmp     al, bl
    jne     .ne
    inc     esi
    inc     edi
    dec     ecx
    jmp     .l
.eq:
    mov     al, 1
    jmp     .r
.ne:
    xor     al, al
.r:
    pop     ebx
    pop     ecx
    pop     edi
    pop     esi
    ret

; co_find_key -- eax=name, ecx=len -> eax = index into co_key_tab, or -1
co_find_key:
    push    esi
    push    edi
    push    ebx
    mov     esi, eax
    xor     ebx, ebx
    mov     edx, co_key_tab
.loop:
    mov     edi, [edx]
    test    edi, edi
    jz      .nf
    cmp     ecx, [edx+4]
    jne     .nx
    call    co_ieq
    test    al, al
    jnz     .found
.nx:
    add     edx, 12
    inc     ebx
    jmp     .loop
.found:
    mov     eax, ebx
    jmp     .r
.nf:
    mov     eax, -1
.r:
    pop     ebx
    pop     edi
    pop     esi
    ret

; co_set_idx -- eax=index, esi=value, ecx=len -> eax = 0 ok / 2 bad value.
; Dispatches to the handler in co_key_tab; handlers may clobber anything.
co_set_idx:
    push    ebx
    push    esi
    push    edi
    push    ebp
    lea     edx, [eax+eax*2]
    mov     edx, [co_key_tab+edx*4+8]
    call    edx
    pop     ebp
    pop     edi
    pop     esi
    pop     ebx
    ret

co_set_enabled:                       ; true/false, on/off, 1/0
    call    co_parse_bool
    test    eax, eax
    js      .bad
    mov     [g_co_on], al
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_parse_bool:                        ; esi=ptr, ecx=len -> eax = 1 / 0 / -1
    cmp     ecx, 4
    jne     .n1
    mov     edi, s_true
    call    co_ieq
    test    al, al
    jnz     .one
    jmp     .bad
.n1:
    cmp     ecx, 2
    jne     .n2
    mov     edi, s_on
    call    co_ieq
    test    al, al
    jnz     .one
    jmp     .bad
.n2:
    cmp     ecx, 1
    jne     .n3
    cmp     byte [esi], '1'
    je      .one
    cmp     byte [esi], '0'
    je      .zero
    jmp     .bad
.n3:
    cmp     ecx, 5
    jne     .n4
    mov     edi, s_false
    call    co_ieq
    test    al, al
    jnz     .zero
    jmp     .bad
.n4:
    cmp     ecx, 3
    jne     .bad
    mov     edi, s_off
    call    co_ieq
    test    al, al
    jnz     .zero
.bad:
    mov     eax, -1
    ret
.one:
    mov     eax, 1
    ret
.zero:
    xor     eax, eax
    ret

co_set_font:                          ; 1..63 printable ASCII; empty = Consolas
    test    ecx, ecx
    jz      .default
    cmp     ecx, 63
    ja      .bad
    mov     edx, ecx
    mov     edi, esi
.chk:
    mov     al, [edi]
    cmp     al, 0x20
    jb      .bad
    cmp     al, 0x7e
    ja      .bad
    inc     edi
    dec     edx
    jnz     .chk
    mov     edi, g_co_font
.copy:
    mov     al, [esi]
    mov     [edi], al
    inc     esi
    inc     edi
    dec     ecx
    jnz     .copy
    mov     byte [edi], 0
    mov     dword [g_co_fontlist], g_co_font
    xor     eax, eax
    ret
.default:
    mov     dword [g_co_fontlist], STR_CONSOLAS
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_fontsize:                      ; 1..72
    mov     eax, esi
    call    co_parse_int
    cmp     eax, 1
    jl      .bad
    cmp     eax, 72
    jg      .bad
    mov     [g_co_sizei], eax
    mov     [g_co_tmp], eax
    fild    dword [g_co_tmp]
    fstp    dword [g_co_size]
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_textcolor:
    mov     eax, esi
    xor     edx, edx
    call    co_parse_color
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_fg], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_bgcolor:
    mov     eax, esi
    xor     edx, edx
    call    co_parse_color
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_bg], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_x:                             ; signed px offset from the HAlign edge (see co_position)
    call    co_parse_sint
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_cx], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_hideonmap:                     ; true/false: hide the minimap + overlay while the game map is open
    call    co_parse_bool
    test    eax, eax
    js      .bad
    mov     [g_co_hidemap], al
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_followonmap:                   ; true/false: the overlay follows the pointer while the game map is open
    call    co_parse_bool
    test    eax, eax
    js      .bad
    mov     [g_co_follow], al
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_mapv:                          ; MapX / MapY / MapW / MapH: signed int px (eax = setting index)
    mov     edi, [co_map_vars-44+eax*4]
    call    co_parse_sint
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [edi], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

; =====================================================================
;  co_mapcal -- "//ffxidb coords mapcal [<L-N> | reset]".  Calibrates the
;  screen rect of the game's full-screen map image (the 512 px zone map)
;  from two pointer samples, so pointer mode can turn the mouse position
;  into map pixels.  Each call records (mouse x, mouse y, map px, map py):
;  with no argument the pointer is assumed to be on the player's own marker
;  (map px = the player's position, g_co_map, from the last frame); with
;  "L-N" it is on the TOP-LEFT corner of that grid cell, i.e. map px
;  (16 + 32*(L-'A'), 16 + 32*(N-1)) -- the client's grid lines.  The second
;  sample completes the fit: scale = dmouse/dmap per axis, left/top =
;  mouse1 - map1*scale, width/height = 512*scale, rounded into
;  MapX/MapY/MapW/MapH and saved.  The two samples must differ by at least
;  one cell (32 map px) on both axes.  ebp = dispatcher frame (for co_join).
; =====================================================================
co_mapcal:
    push    ebx
    cmp     dword [ebp-0x30], 2
    jbe     .player
    call    co_join                   ; -> g_co_join, ecx = len
    mov     esi, g_co_join
    cmp     ecx, 5
    jne     .parse
    mov     edi, s_reset
    call    co_ieq
    test    al, al
    jz      .parse
    mov     dword [g_cal_n], 0
    mov     eax, msg_cal_reset
    call    co_print
    jmp     .out
.parse:
    test    ecx, ecx
    jz      .bad
    movzx   eax, byte [esi]           ; letter A..Z (either case)
    or      al, 0x20
    sub     al, 'a'
    cmp     al, 25
    ja      .bad
    shl     eax, 5                    ; * 32
    add     eax, CO_ORIGIN
    cvtsi2ss xmm2, eax                ; map px of the cell's left line
    inc     esi
    dec     ecx
.dash:
    test    ecx, ecx
    jz      .bad
    movzx   eax, byte [esi]
    sub     al, '0'
    cmp     al, 9
    jbe     .num
    inc     esi                       ; skip the dash (ASCII or Shift-JIS bytes)
    dec     ecx
    jmp     .dash
.num:
    mov     eax, esi
    call    co_parse_int              ; -> eax, -1 when bad
    cmp     eax, 1
    jl      .bad
    cmp     eax, 32
    jg      .bad
    dec     eax
    shl     eax, 5
    add     eax, CO_ORIGIN
    cvtsi2ss xmm3, eax                ; map px of the cell's top line
    jmp     .have
.player:
    movss   xmm2, [g_co_map]          ; the player's map position (last frame)
    movss   xmm3, [g_co_map+4]
.have:
    mov     esi, [g_co_this]
    movss   xmm0, [esi+FLD_MOUSEX]
    movss   xmm1, [esi+FLD_MOUSEY]
    mov     eax, [g_cal_n]
    shl     eax, 4
    movss   [g_cal+eax], xmm0
    movss   [g_cal+eax+4], xmm1
    movss   [g_cal+eax+8], xmm2
    movss   [g_cal+eax+12], xmm3
    cmp     dword [g_cal_n], 0
    jne     .second
    mov     dword [g_cal_n], 1
    mov     eax, msg_cal1
    call    co_print
    jmp     .out
.second:
    mov     dword [g_cal_n], 0
    movss   xmm4, [g_cal+16+8]        ; d map x
    subss   xmm4, [g_cal+8]
    movss   xmm5, [g_cal+16+12]       ; d map y
    subss   xmm5, [g_cal+12]
    movss   xmm6, xmm4
    andps   xmm6, [abs_mask]
    comiss  xmm6, [co_f32]
    jb      .close
    movss   xmm6, xmm5
    andps   xmm6, [abs_mask]
    comiss  xmm6, [co_f32]
    jb      .close
    movss   xmm0, [g_cal+16]          ; sx = d mouse x / d map x
    subss   xmm0, [g_cal]
    divss   xmm0, xmm4
    movss   xmm1, [g_cal+16+4]        ; sy
    subss   xmm1, [g_cal+4]
    divss   xmm1, xmm5
    xorps   xmm6, xmm6
    comiss  xmm0, xmm6                ; both scales must be positive (samples not swapped per axis)
    jbe     .close
    comiss  xmm1, xmm6
    jbe     .close
    movss   xmm2, [g_cal+8]           ; left = mouse1x - map1x * sx
    mulss   xmm2, xmm0
    movss   xmm6, [g_cal]
    subss   xmm6, xmm2
    movss   xmm3, [g_cal+12]          ; top = mouse1y - map1y * sy
    mulss   xmm3, xmm1
    movss   xmm7, [g_cal+4]
    subss   xmm7, xmm3
    mulss   xmm0, [co_f512]           ; width  = 512 * sx
    mulss   xmm1, [co_f512]           ; height = 512 * sy
    cvtss2si eax, xmm6
    mov     [g_co_mapx], eax
    cvtss2si eax, xmm7
    mov     [g_co_mapy], eax
    cvtss2si eax, xmm0
    mov     [g_co_mapw], eax
    cvtss2si eax, xmm1
    mov     [g_co_maph], eax
    mov     esi, [g_co_this]
    mov     ecx, [esi+FLD_CORE]
    add     ecx, SETTINGS_OFF
    call    FUN_save_all              ; persist MapX/MapY/MapW/MapH
    mov     edi, g_co_out
    mov     esi, msg_cal_done
    call    co_strcpy
    mov     eax, [g_co_mapx]
    call    co_itoa
    mov     byte [edi], ' '
    inc     edi
    mov     eax, [g_co_mapy]
    call    co_itoa
    mov     byte [edi], ' '
    inc     edi
    mov     eax, [g_co_mapw]
    call    co_itoa
    mov     byte [edi], ' '
    inc     edi
    mov     eax, [g_co_maph]
    call    co_itoa
    mov     byte [edi], 0
    mov     eax, g_co_out
    call    co_print
    jmp     .out
.close:
    mov     eax, msg_cal_close
    call    co_print
    jmp     .out
.bad:
    mov     eax, msg_cal_bad
    call    co_print
.out:
    pop     ebx
    ret

co_set_halign:                        ; left / right / center
    cmp     ecx, 4
    jne     .n1
    mov     edi, s_left
    call    co_ieq
    test    al, al
    jz      .bad
    mov     dword [g_co_ha], CO_HA_LEFT
    jmp     .ok
.n1:
    cmp     ecx, 5
    jne     .n2
    mov     edi, s_right
    call    co_ieq
    test    al, al
    jz      .bad
    mov     dword [g_co_ha], CO_HA_RIGHT
    jmp     .ok
.n2:
    cmp     ecx, 6
    jne     .bad
    mov     edi, s_center
    call    co_ieq
    test    al, al
    jz      .bad
    mov     dword [g_co_ha], CO_HA_CENTER
.ok:
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_y:                             ; signed px offset from the VAlign edge (see co_position)
    call    co_parse_sint
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_cy], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_valign:                        ; top / bottom / center
    cmp     ecx, 3
    jne     .n1
    mov     edi, s_top
    call    co_ieq
    test    al, al
    jz      .bad
    mov     dword [g_co_va], CO_VA_TOP
    jmp     .ok
.n1:
    cmp     ecx, 6
    jne     .bad
    mov     edi, s_bottom
    call    co_ieq
    test    al, al
    jz      .n2
    mov     dword [g_co_va], CO_VA_BOTTOM
    jmp     .ok
.n2:
    mov     edi, s_center
    call    co_ieq
    test    al, al
    jz      .bad
    mov     dword [g_co_va], CO_VA_CENTER
.ok:
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

; The sign may be an ASCII '-', or one of the Shift-JIS dashes the game's
; chat input can substitute for it (0x81 0x5B..0x5D, 0x81 0x7C); spaces
; between the sign and the digits are skipped so a split "- 1" also works.
co_parse_sint:                        ; esi=ptr, ecx=len -> eax = signed int (|v| <= 16383); g_co_ok
    mov     byte [g_co_ok], 1
    xor     edx, edx
    test    ecx, ecx
    jz      .bad
    cmp     byte [esi], '-'
    je      .neg1
    cmp     ecx, 2
    jb      .num
    cmp     byte [esi], 0x81
    jne     .num
    mov     al, [esi+1]
    cmp     al, 0x7c
    je      .neg2
    sub     al, 0x5b
    cmp     al, 2
    ja      .num
.neg2:
    inc     esi                       ; second byte of the double-byte dash
    dec     ecx
.neg1:
    inc     esi
    dec     ecx
    inc     edx                       ; remember the sign
.skip:
    test    ecx, ecx
    jz      .bad
    cmp     byte [esi], ' '
    jne     .num
    inc     esi
    dec     ecx
    jmp     .skip
.num:
    push    edx
    mov     eax, esi
    call    co_parse_int              ; -1 = empty / no digit / too big
    pop     edx
    test    eax, eax
    js      .bad
    test    edx, edx
    jz      .ok
    neg     eax
.ok:
    ret
.bad:
    mov     byte [g_co_ok], 0
    ret

; co_fmt_value -- eax=index -> g_co_val holds the setting as text (what the
; command shows and what is written to the file).
co_fmt_value:
    push    ebx
    push    esi
    push    edi
    mov     edi, g_co_val
    cmp     eax, 1
    jb      .en
    je      .font
    cmp     eax, 2
    je      .size
    cmp     eax, 3
    je      .fg
    cmp     eax, 4
    je      .bg
    cmp     eax, 5
    je      .x
    cmp     eax, 6
    je      .y
    cmp     eax, 7
    je      .va
    cmp     eax, 8
    je      .ha
    cmp     eax, 9
    je      .hide
    cmp     eax, 10
    je      .follow
    mov     eax, [co_map_vars-44+eax*4]  ; 11..14 = MapX / MapY / MapW / MapH
    mov     eax, [eax]
    jmp     .int
.follow:
    mov     esi, s_true                  ; 10 = FollowOnMap
    cmp     byte [g_co_follow], 0
    jne     .cp
    mov     esi, s_false
    jmp     .cp
.hide:
    mov     esi, s_true                  ; 9 = HideOnMap
    cmp     byte [g_co_hidemap], 0
    jne     .cp
    mov     esi, s_false
    jmp     .cp
.ha:
    mov     esi, [g_co_ha]               ; 8 = HAlign
    mov     esi, [co_ha_names+esi*4]
    jmp     .cp
.va:
    mov     esi, [g_co_va]               ; 7 = VAlign
    mov     esi, [co_va_names+esi*4]
    jmp     .cp
.y:
    mov     eax, [g_co_cy]
    jmp     .int
.x:
    mov     eax, [g_co_cx]
    jmp     .int
.size:
    mov     eax, [g_co_sizei]
.int:
    call    co_itoa
    mov     byte [edi], 0
    jmp     .done
.en:
    mov     esi, s_true
    cmp     byte [g_co_on], 0
    jne     .cp
    mov     esi, s_false
    jmp     .cp
.font:
    mov     esi, [g_co_fontlist]
.cp:
    call    co_strcpy
    jmp     .done
.fg:
    mov     eax, [g_co_fg]
    jmp     .hex
.bg:
    mov     eax, [g_co_bg]
.hex:
    call    co_hex8
.done:
    pop     edi
    pop     esi
    pop     ebx
    ret

; co_debug -- prints the overlay's internal state (all values as #hex dwords;
; floats are raw IEEE bits).  g_co_this must be set.
co_debug:
    mov     edi, g_co_out
    mov     esi, s_dbg_el
    call    co_strcpy
    mov     eax, [g_co_label]
    call    co_dbg_dw
    mov     eax, [g_co_label]
    test    eax, eax
    jz      .l1
    mov     eax, [eax]
.l1:
    call    co_dbg_dw                 ; vtable
    mov     eax, [g_co_hk_update]
    call    co_dbg_dw
    mov     eax, [g_co_hk_draw]
    call    co_dbg_dw
    movzx   eax, byte [g_co_hook_on]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    mov     esi, [g_co_label]
    test    esi, esi
    jz      .frame
    mov     edi, g_co_out
    push    esi
    mov     esi, s_dbg_fl
    call    co_strcpy
    pop     esi
    movzx   eax, byte [esi+0x1c]      ; alive
    call    co_dbg_dw
    movzx   eax, byte [esi+0x30]      ; visible (requested)
    call    co_dbg_dw
    mov     eax, [esi+0xe0]           ; e0 e1 e2 e3 as one dword
    call    co_dbg_dw
    mov     eax, [esi+0xe4]           ; text width
    call    co_dbg_dw
    mov     eax, [esi+0xe8]           ; text height
    call    co_dbg_dw
    mov     eax, [esi+0x50]           ; location x
    call    co_dbg_dw
    mov     eax, [esi+0x54]           ; location y
    call    co_dbg_dw
    mov     eax, [esi+0x20]           ; device
    call    co_dbg_dw
    mov     eax, [esi+0x24]           ; text texture
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
.frame:
    mov     edi, g_co_out
    mov     esi, s_dbg_pl
    call    co_strcpy
    mov     eax, [g_co_px]
    call    co_dbg_dw
    mov     eax, [g_co_py]
    call    co_dbg_dw
    mov     eax, [g_co_w]
    call    co_dbg_dw
    mov     eax, [g_co_h]
    call    co_dbg_dw
    mov     eax, [g_co_ew]
    call    co_dbg_dw
    mov     eax, [g_co_eh]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    mov     edi, g_co_out
    mov     esi, s_dbg_fr
    call    co_strcpy
    mov     esi, [g_co_this]
    mov     eax, [esi]                ; frame left
    call    co_dbg_dw
    mov     eax, [esi+4]              ; frame top
    call    co_dbg_dw
    mov     eax, [esi+8]              ; ppu
    call    co_dbg_dw
    mov     eax, [esi+0xa0]           ; frame width (units)
    call    co_dbg_dw
    mov     eax, [esi+0xa4]           ; frame height (units)
    call    co_dbg_dw
    mov     eax, [esi+0xd8]           ; FFXIDB's device
    call    co_dbg_dw
    mov     eax, [g_co_va]
    call    co_dbg_dw
    mov     eax, [g_co_cy]
    call    co_dbg_dw
    movzx   eax, byte [g_co_on]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    ; map menu: ffx base, mapframe object, its +0x10 +0x34, bytes +0x6e +0x70 +0x75, manager +0x54 (focus), gate flags
    call    co_ffx_init
    mov     edi, g_co_out
    mov     esi, s_dbg_map
    call    co_strcpy
    mov     eax, [g_co_ffx]
    call    co_dbg_dw
    push    edi
    call    co_map_find
    pop     edi
    mov     [g_co_tmp], eax
    call    co_dbg_dw
    mov     esi, [g_co_tmp]
    test    esi, esi
    jz      .mgr
    mov     eax, [esi+MENU_STATE]
    call    co_dbg_dw
    mov     eax, [esi+MENU_FLAGS]
    call    co_dbg_dw
    movzx   eax, byte [esi+MENU_VIS]
    call    co_dbg_dw
    movzx   eax, byte [esi+0x70]
    call    co_dbg_dw
    movzx   eax, byte [esi+0x75]
    call    co_dbg_dw
.mgr:
    mov     eax, [g_co_ffx]
    test    eax, eax
    jz      .flags
    mov     eax, [eax+FFX_MGR_RVA+0x54]
    call    co_dbg_dw
.flags:
    movzx   eax, byte [g_co_hidemap]
    call    co_dbg_dw
    movzx   eax, byte [g_co_mapopen]
    call    co_dbg_dw
    movzx   eax, byte [g_co_follow]
    call    co_dbg_dw
    movzx   eax, byte [g_co_ptr]
    call    co_dbg_dw
    mov     esi, [g_co_this]
    mov     eax, [esi+FLD_MOUSEX]     ; last pointer position (floats, screen px)
    call    co_dbg_dw
    mov     eax, [esi+FLD_MOUSEY]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    mov     edi, g_co_out
    mov     esi, s_dbg_rect
    call    co_strcpy
    mov     eax, [g_co_mapx]
    call    co_dbg_dw
    mov     eax, [g_co_mapy]
    call    co_dbg_dw
    mov     eax, [g_co_mapw]
    call    co_dbg_dw
    mov     eax, [g_co_maph]
    call    co_dbg_dw
    mov     eax, [g_cal_n]
    call    co_dbg_dw
    mov     eax, [g_co_x]
    call    co_dbg_dw
    mov     eax, [g_co_y]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    ret

; co_memdump -- "coords mem": prints the LuaCore.dll and FFXiMain.dll bases,
; LuaCore's context and the game menu structure it reads menu_open from,
; then 0x100 bytes of that structure as hex dwords (8 lines of 8).  A
; reverse-engineering aid for finding the active-menu name.
co_memdump:
    push    ws_luacore
    call    [IAT_GetModuleHandleW]
    mov     [g_co_m0], eax               ; LuaCore base
    push    ws_ffximain
    call    [IAT_GetModuleHandleW]
    mov     [g_co_m1], eax               ; FFXiMain base
    xor     eax, eax
    mov     [g_co_m2], eax
    mov     [g_co_m3], eax
    mov     eax, [g_co_m0]
    test    eax, eax
    jz      .hdr
    mov     eax, [eax+LC_CTX_RVA]
    mov     [g_co_m2], eax               ; ctx
    test    eax, eax
    jz      .hdr
    mov     eax, [eax+0x38]
    mov     [g_co_m3], eax               ; menu structure
.hdr:
    mov     edi, g_co_out
    mov     esi, s_mem_hdr
    call    co_strcpy
    mov     eax, [g_co_m0]
    call    co_dbg_dw
    mov     eax, [g_co_m1]
    call    co_dbg_dw
    mov     eax, [g_co_m2]
    call    co_dbg_dw
    mov     eax, [g_co_m3]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
co_memdump_at:                           ; dump 0x100 bytes at g_co_m3 (8 lines of 8 dwords)
    mov     esi, [g_co_m3]
    test    esi, esi
    jz      .r
    mov     dword [g_co_i], 0
.line:
    mov     edi, g_co_out
    push    esi
    mov     esi, s_mem_ln
    call    co_strcpy
    pop     esi
    mov     eax, [g_co_i]
    call    co_dbg_dw                    ; offset of this line
    mov     ecx, 8
.dw:
    push    ecx
    mov     eax, [esi]
    call    co_dbg_dw
    add     esi, 4
    pop     ecx
    dec     ecx
    jnz     .dw
    push    esi
    mov     eax, g_co_out
    call    co_print
    pop     esi
    add     dword [g_co_i], 32
    cmp     dword [g_co_i], 0x100
    jb      .line
.r:
    ret

; co_parse_hex -- esi=ptr, ecx=len -> eax; accepts "#", "0x" or bare hex, 1..8 digits; g_co_ok
co_parse_hex:
    mov     byte [g_co_ok], 0
    xor     eax, eax
    test    ecx, ecx
    jz      .r
    cmp     byte [esi], '#'
    jne     .n0x
    inc     esi
    dec     ecx
    jmp     .go
.n0x:
    cmp     ecx, 2
    jb      .go
    cmp     word [esi], '0x'
    jne     .go
    add     esi, 2
    sub     ecx, 2
.go:
    test    ecx, ecx
    jz      .r
    cmp     ecx, 8
    ja      .r
    xor     eax, eax
.l:
    movzx   edx, byte [esi]
    sub     dl, '0'
    cmp     dl, 9
    jbe     .d
    sub     dl, 'A' - '0'
    cmp     dl, 5
    jbe     .a
    sub     dl, 'a' - 'A'
    cmp     dl, 5
    ja      .r
.a:
    add     dl, 10
.d:
    shl     eax, 4
    or      eax, edx
    inc     esi
    dec     ecx
    jnz     .l
    mov     byte [g_co_ok], 1
.r:
    ret

; co_k32_init -- resolve the kernel32 routines in co_k32_tab (once)
co_k32_init:
    cmp     dword [g_k32_vq], 0
    jne     .r
    push    ws_kernel32
    call    [IAT_GetModuleHandleW]
    test    eax, eax
    jz      .r
    mov     esi, co_k32_tab
    mov     edi, eax
.l:
    mov     eax, [esi]                ; name
    test    eax, eax
    jz      .r
    push    eax
    push    edi
    call    [IAT_GetProcAddress]
    mov     ecx, [esi+4]              ; slot
    mov     [ecx], eax
    add     esi, 8
    jmp     .l
.r:
    ret

; co_dumpimg -- "coords dumpimg": write FFXiMain.dll's live (unpacked) image
; to C:\ffximain_dump.bin, RVA-indexed (unreadable pages written as zeros),
; for offline analysis.  The on-disk DLL is packed, so this is the only way
; to disassemble the menu code.
co_dumpimg:
    pushad
    call    co_k32_init
    cmp     dword [g_k32_cf], 0
    je      .fail
    push    ws_ffximain
    call    [IAT_GetModuleHandleW]
    test    eax, eax
    jz      .fail
    mov     [g_co_m1], eax            ; base
    mov     ecx, [eax+0x3c]
    mov     ecx, [eax+ecx+0x50]
    add     ecx, eax
    mov     [g_co_m2], ecx            ; end
    push    0                         ; hTemplate
    push    0x80                      ; FILE_ATTRIBUTE_NORMAL
    push    2                         ; CREATE_ALWAYS
    push    0                         ; security
    push    0                         ; no sharing
    push    0x40000000                ; GENERIC_WRITE
    push    s_dumppath
    call    [g_k32_cf]
    cmp     eax, -1
    je      .fail
    mov     [g_co_m0], eax            ; handle
    mov     esi, [g_co_m1]
.region:
    cmp     esi, [g_co_m2]
    jae     .close
    mov     ebx, esi
    call    co_region
    test    eax, eax
    jz      .close
    mov     edi, [g_co_rnext]
    cmp     edi, [g_co_m2]
    jbe     .len
    mov     edi, [g_co_m2]
.len:
    sub     edi, esi                  ; bytes in this region (within the image)
    cmp     eax, 1
    jne     .zeros
    push    0
    push    g_co_m3
    push    edi
    push    esi
    push    dword [g_co_m0]
    call    [g_k32_wf]                ; WriteFile(h, esi, len, &written, 0)
    add     esi, edi
    jmp     .region
.zeros:
    test    edi, edi
    jz      .region
    mov     ecx, edi
    cmp     ecx, 4096
    jbe     .z1
    mov     ecx, 4096
.z1:
    push    ecx                       ; keep the chunk length across the call
    push    0
    push    g_co_m3
    push    ecx
    push    g_zero
    push    dword [g_co_m0]
    call    [g_k32_wf]                ; WriteFile(h, zeros, len, &written, 0)
    pop     ecx
    add     esi, ecx
    sub     edi, ecx
    jmp     .zeros
.close:
    push    dword [g_co_m0]
    call    [g_k32_ch]
    mov     edi, g_co_out
    mov     esi, s_dump_done
    call    co_strcpy
    mov     eax, [g_co_m1]
    call    co_dbg_dw
    mov     eax, [g_co_m2]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    popad
    ret
.fail:
    mov     eax, s_dump_fail
    call    co_print
    popad
    ret

; co_region -- ebx = address: VirtualQuery into g_mbi.  Returns eax = 0 at
; the end of user space / on failure; else [g_mbi] filled, g_co_rnext =
; region end, and al = 1 when the region is committed and readable.
co_region:
    cmp     ebx, 0x7fff0000
    jae     .fail
    push    28
    push    g_mbi
    push    ebx
    call    [g_k32_vq]
    test    eax, eax
    jz      .fail
    mov     eax, [g_mbi]              ; BaseAddress
    add     eax, [g_mbi+12]           ; + RegionSize
    jc      .fail
    mov     [g_co_rnext], eax
    cmp     dword [g_mbi+16], 0x1000  ; State == MEM_COMMIT
    jne     .skip
    mov     eax, [g_mbi+20]           ; Protect
    test    eax, 0x100                ; PAGE_GUARD
    jnz     .skip
    and     eax, 0xff
    cmp     eax, 0x02                 ; PAGE_READONLY
    je      .ok
    cmp     eax, 0x04                 ; PAGE_READWRITE
    je      .ok
    cmp     eax, 0x08                 ; PAGE_WRITECOPY
    je      .ok
    cmp     eax, 0x20                 ; PAGE_EXECUTE_READ
    je      .ok
    cmp     eax, 0x40                 ; PAGE_EXECUTE_READWRITE
    je      .ok
    cmp     eax, 0x80                 ; PAGE_EXECUTE_WRITECOPY
    je      .ok
.skip:
    mov     eax, 2                    ; region exists but is not readable
    ret
.ok:
    mov     eax, 1
    ret
.fail:
    xor     eax, eax
    ret

; co_find -- "coords find": scan every committed readable region for the
; bytes "menu    " (menu + 4 spaces: FFXI's active-menu name format) and
; print up to 12 hits with 32 bytes of text each; hits inside FFXiMain.dll's
; image are tagged with their RVA.
co_find:
    pushad
    call    co_k32_init
    cmp     dword [g_k32_vq], 0
    je      .done
    push    ws_ffximain
    call    [IAT_GetModuleHandleW]
    mov     [g_co_m1], eax            ; FFXiMain base
    xor     ecx, ecx
    test    eax, eax
    jz      .nosz
    mov     ecx, [eax+0x3c]
    mov     ecx, [eax+ecx+0x50]       ; SizeOfImage
.nosz:
    mov     [g_co_m2], ecx
    xor     ebx, ebx
    mov     dword [g_co_i], 0
.region:
    call    co_region
    test    eax, eax
    jz      .done
    cmp     eax, 1
    jne     .next
    mov     esi, [g_mbi]
    mov     edi, [g_co_rnext]
    sub     edi, 32                   ; keep the 32-byte print inside the region
    jc      .next
.scan:
    cmp     esi, edi
    jae     .next
    cmp     dword [esi], 0x756e656d   ; "menu"
    jne     .adv
    cmp     dword [esi+4], 0x20202020 ; "    "
    jne     .adv
    call    co_find_print
    inc     dword [g_co_i]
    cmp     dword [g_co_i], 12
    jae     .done
.adv:
    inc     esi
    jmp     .scan
.next:
    mov     ebx, [g_co_rnext]
    jmp     .region
.done:
    mov     edi, g_co_out
    mov     esi, s_find_done
    call    co_strcpy
    mov     eax, [g_co_i]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    popad
    ret

; co_find_print -- esi = hit: "co find #addr img+#rva|heap: <32 chars>"
co_find_print:
    push    esi
    push    edi
    mov     edi, g_co_out
    push    esi
    mov     esi, s_find_hit
    call    co_strcpy
    pop     esi
    mov     eax, esi
    call    co_dbg_dw
    mov     eax, esi
    sub     eax, [g_co_m1]
    cmp     eax, [g_co_m2]
    jae     .heap
    push    esi
    push    eax
    mov     esi, s_img
    call    co_strcpy
    pop     eax
    call    co_dbg_dw
    pop     esi
    jmp     .txt
.heap:
    push    esi
    mov     esi, s_heap
    call    co_strcpy
    pop     esi
.txt:
    mov     ecx, 32
.c:
    mov     al, [esi]
    cmp     al, 0x20
    jb      .dot
    cmp     al, 0x7e
    jbe     .put
.dot:
    mov     al, '.'
.put:
    mov     [edi], al
    inc     esi
    inc     edi
    dec     ecx
    jnz     .c
    mov     byte [edi], 0
    mov     eax, g_co_out
    call    co_print
    pop     edi
    pop     esi
    ret

; co_ptrs -- "coords ptrs #addr": scan FFXiMain.dll's image for dwords within
; +/-0x400 of g_co_m3 and print "img+#rva -> #value" (up to 16 hits).
co_ptrs:
    pushad
    call    co_k32_init
    cmp     dword [g_k32_vq], 0
    je      .done
    push    ws_ffximain
    call    [IAT_GetModuleHandleW]
    test    eax, eax
    jz      .done
    mov     [g_co_m1], eax
    mov     ecx, [eax+0x3c]
    mov     ecx, [eax+ecx+0x50]
    add     ecx, eax
    mov     [g_co_m2], ecx            ; image end
    mov     ebx, eax
    mov     dword [g_co_i], 0
.region:
    cmp     ebx, [g_co_m2]
    jae     .done
    call    co_region
    test    eax, eax
    jz      .done
    cmp     eax, 1
    jne     .next
    mov     esi, [g_mbi]
    cmp     esi, ebx
    jae     .s0
    mov     esi, ebx
.s0:
    mov     edi, [g_co_rnext]
    cmp     edi, [g_co_m2]
    jbe     .s1
    mov     edi, [g_co_m2]
.s1:
    sub     edi, 4
.scan:
    cmp     esi, edi
    ja      .next
    mov     eax, [esi]
    sub     eax, [g_co_m3]
    add     eax, 0x400
    cmp     eax, 0x800
    ja      .adv
    push    esi
    push    edi
    mov     edi, g_co_out
    push    esi
    mov     esi, s_ptr_hit
    call    co_strcpy
    pop     esi
    mov     eax, esi
    sub     eax, [g_co_m1]
    call    co_dbg_dw
    mov     eax, [esi]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    pop     edi
    pop     esi
    inc     dword [g_co_i]
    cmp     dword [g_co_i], 16
    jae     .done
.adv:
    add     esi, 4
    jmp     .scan
.next:
    mov     ebx, [g_co_rnext]
    jmp     .region
.done:
    mov     edi, g_co_out
    mov     esi, s_ptrs_done
    call    co_strcpy
    mov     eax, [g_co_i]
    call    co_dbg_dw
    mov     eax, g_co_out
    call    co_print
    popad
    ret

; co_dbg_dw -- eax=value, edi=dst: appends "#XXXXXXXX "
co_dbg_dw:
    call    co_hex8
    mov     byte [edi], ' '
    inc     edi
    mov     byte [edi], 0
    ret

; co_strcpy -- esi=src, edi=dst: copies through the NUL, leaves edi ON the NUL
co_strcpy:
.l:
    mov     al, [esi]
    mov     [edi], al
    test    al, al
    jz      .r
    inc     esi
    inc     edi
    jmp     .l
.r:
    ret

; co_hex8 -- eax=ARGB, edi=dst: writes "#AARRGGBB", NUL; edi left on the NUL
co_hex8:
    mov     byte [edi], '#'
    inc     edi
    mov     ecx, 8
.l:
    rol     eax, 4
    mov     dl, al
    and     dl, 0xf
    cmp     dl, 10
    jb      .d
    add     dl, 'A' - '0' - 10
.d:
    add     dl, '0'
    mov     [edi], dl
    inc     edi
    dec     ecx
    jnz     .l
    mov     byte [edi], 0
    ret

; co_join -- dispatcher tokens [2..count) joined with spaces -> g_co_join;
; ecx = length (capped at 78).  ebp = dispatcher frame.
co_join:
    push    esi
    push    edi
    push    ebx
    mov     edi, g_co_join
    mov     ebx, [ebp-0x34]
    mov     ebx, [ebx]
    add     ebx, 0x30                 ; token[2]
    mov     esi, [ebp-0x30]
    sub     esi, 2
.tok:
    mov     eax, ebx
    cmp     dword [ebx+0x14], 0xf
    jbe     .sso
    mov     eax, [ebx]
.sso:
    mov     ecx, [ebx+0x10]
.cp:
    test    ecx, ecx
    jz      .cpd
    cmp     edi, g_co_join+78
    jae     .cpd
    mov     dl, [eax]
    mov     [edi], dl
    inc     eax
    inc     edi
    dec     ecx
    jmp     .cp
.cpd:
    add     ebx, 0x18
    dec     esi
    jz      .end
    cmp     edi, g_co_join+78
    jae     .end
    mov     byte [edi], ' '
    inc     edi
    jmp     .tok
.end:
    mov     byte [edi], 0
    mov     ecx, edi
    sub     ecx, g_co_join
    pop     ebx
    pop     edi
    pop     esi
    ret

; co_print -- eax=C string -> the Windower console, through the same service
; the stock plugin uses for "FFXIDB: Invalid Color ..." (core+8, slot 0xc,
; stdcall(service, text)).  Needs g_co_this.
co_print:
    push    ecx
    push    edx
    mov     ecx, [g_co_this]
    mov     ecx, [ecx+FLD_CORE]
    mov     ecx, [ecx+8]
    push    eax
    push    ecx
    mov     edx, [ecx]
    call    [edx+0xc]
    pop     edx
    pop     ecx
    ret

; co_show_line -- eax=index: prints "  Name: value"
co_show_line:
    push    ebx
    push    esi
    push    edi
    mov     ebx, eax
    mov     edi, g_co_out
    mov     word [edi], '  '
    add     edi, 2
    lea     ecx, [ebx+ebx*2]
    mov     esi, [co_key_tab+ecx*4]
    call    co_strcpy
    mov     esi, s_colon
    call    co_strcpy
    mov     eax, ebx
    call    co_fmt_value
    mov     esi, g_co_val
    call    co_strcpy
    mov     eax, g_co_out
    call    co_print
    pop     edi
    pop     esi
    pop     ebx
    ret

; cave_save -- called from the full settings rewrite (hook at 0x100239e2,
; displacing "mov [ebp-0x244],eax" right after the <global> element has been
; created and linked).  Appends the <Coords> block to <global>.
cave_save:
    mov     [ebp-0x244], eax          ; displaced
    pushad
    mov     edi, eax                  ; <global> TiXmlElement
    call    co_save_block
    popad
    ret

; co_save_block -- edi = parent element.  Uses the stock TinyXML the same way
; FUN_100238d0 writes "global": build a stack temp, InsertEndChild (clones
; it), destroy the temp.  [ebx] = TiXmlElement temp (0x8c bytes),
; [ebx+0x90] = TiXmlText temp (0x44 bytes: node 0x40 + cdata flag).
co_save_block:
    sub     esp, 0xe0
    mov     ebx, esp
    push    kd_coords
    mov     ecx, ebx
    call    FUN_xml_elem_ctor
    push    eax
    mov     ecx, edi
    call    FUN_xml_insert
    mov     ecx, eax
    mov     edx, [eax]
    call    [edx+0x14]                ; ToElement
    mov     esi, eax                  ; <Coords>
    call    co_xml_elem_kill
    mov     dword [g_co_i], 0
.k:
    mov     eax, [g_co_i]
    call    co_fmt_value              ; -> g_co_val
    mov     eax, [g_co_i]
    lea     ecx, [eax+eax*2]
    mov     eax, [co_key_tab+ecx*4]   ; canonical name
    call    co_xml_add_text
    inc     dword [g_co_i]
    cmp     dword [g_co_i], CO_NKEYS
    jb      .k
    add     esp, 0xe0
    ret

; co_xml_add_text -- esi=parent element, eax=name; appends <name>g_co_val</name>
co_xml_add_text:
    push    eax
    mov     ecx, ebx
    call    FUN_xml_elem_ctor
    push    eax
    mov     ecx, esi
    call    FUN_xml_insert
    mov     ecx, eax
    mov     edx, [eax]
    call    [edx+0x14]                ; ToElement -> child
    push    eax
    call    co_xml_elem_kill
    pop     edi
    push    g_co_val
    lea     ecx, [ebx+0x90]
    call    FUN_xml_comment_ctor         ; same layout as TiXmlText; re-type it before cloning:
    mov     dword [ebx+0x90], VT_XML_TEXT      ; vftable (Clone() is virtual -> a TiXmlText)
    mov     dword [ebx+0x90+0x14], XML_TYPE_TEXT
    mov     dword [ebx+0x90+0x40], 0           ; cdata = false
    push    eax
    mov     ecx, edi
    call    FUN_xml_insert
    mov     dword [ebx+0x90], VT_XML_TEXT
    lea     ecx, [ebx+0x90]
    call    FUN_xml_node_dtor
    ret

; co_xml_elem_kill -- destroy the TiXmlElement temp at [ebx] (stock sequence)
co_xml_elem_kill:
    mov     dword [ebx], VT_XML_ELEM
    mov     ecx, ebx
    call    FUN_xml_elem_dtor
    lea     ecx, [ebx+0x40]
    call    FUN_xml_attr_dtor
    mov     ecx, ebx
    call    FUN_xml_node_dtor
    ret

; co_itoa -- eax=signed value, edi=dest; writes ASCII, advances edi. clobbers eax/ebx/ecx/edx
co_itoa:
    test    eax, eax
    jns     .pos
    mov     byte [edi], '-'
    inc     edi
    neg     eax
.pos:
    xor     ecx, ecx
    mov     ebx, 10
.dloop:
    xor     edx, edx
    div     ebx
    add     dl, '0'
    push    edx
    inc     ecx
    test    eax, eax
    jnz     .dloop
.ploop:
    pop     eax
    mov     [edi], al
    inc     edi
    dec     ecx
    jnz     .ploop
    ret

; co_build -- assemble "(x, y) L-N" into g_co_buf from g_co_x/g_co_y/g_co_gl/g_co_gn
co_build:
    mov     edi, g_co_buf
    mov     byte [edi], '('
    inc     edi
    mov     eax, [g_co_x]
    call    co_itoa
    mov     byte [edi], ','
    inc     edi
    mov     byte [edi], ' '
    inc     edi
    mov     eax, [g_co_y]
    call    co_itoa
    mov     byte [edi], ')'
    inc     edi
    mov     byte [edi], ' '
    inc     edi
    mov     al, [g_co_gl]
    mov     [edi], al
    inc     edi
    mov     byte [edi], '-'
    inc     edi
    mov     eax, [g_co_gn]
    call    co_itoa
    mov     byte [edi], 0
    ret

; co_position -- fill g_co_px/g_co_py (floats). esi=this.  Called inside
; co_render's pushad after GetSize/GetExtents, so eax is free.
;
; Vertical: the box (the element's background, g_co_eh tall from GetExtents)
; is anchored to the VISIBLE frame.  RenderImpl draws the frame texture over
; the quad from (this+0, this+4) with size (ppu*this+0xa0, ppu*this+0xa4) px
; (the [esp+8]/[esp+0x10] locals stored at 10070d04/10070d2c, vertices at
; 10071246), but the art has transparent margins and a faint outer glow: the
; solid navy line (alpha >= 200) spans rows/cols 19..228 of 248 in the stock
; ring and 19..229 in the square art (measured by the patcher), so the
; visible frame is the quad inset by those fractions of its size: the
; co_ins_* tables hold (top, top+bottom, left, left+right) fractions, chosen
; by the square flag.  Both the quad and the box cover pixel rows [y, y+h),
; so "bottom rows coincide" is py + eh == top' + H'.  Y is a signed pixel
; offset from the chosen edge:
;   bottom  box bottom = frame bottom - Y   (Y > 0 moves it up, into the frame)
;   top     box top    = frame top    + Y   (Y > 0 moves it down, into the frame)
;   center  box centre = frame centre + Y   (Y > 0 moves it down)
; Verified in Hook.dll's element update (FUN_100789b0): the location is the
; top-left of the background box, whose size is text + the four borders, and
; GetExtents returns exactly that box; the box quad uses the same -0.5
; pixel-centre convention as the frame quad.
; Horizontal: the same against the frame's left/right edges with HAlign/X:
;   left    box left   = frame left  + X   (X > 0 moves it right, into the frame)
;   right   box right  = frame right - X   (X > 0 moves it left, into the frame)
;   center  box centre = frame centre + X  (X > 0 moves it right)
; Pointer mode (g_co_ptr, set by co_overlay while the game's full-screen map
; is open and FollowOnMap is on): the box is centred under the pointer, its
; top CO_PTR_GAP px below the hotspot (the stock hover label does the mirror
; image above the pointer: mouse - (w/2, h + 5)), rounded to whole pixels
; like the stock label.
; Units: the frame quad and the pointer are back-buffer pixels, but Hook.dll places and sizes text elements in UI units and
; multiplies by Windower's UI scale when it builds the vertices (2.5 with
; uiscale 2.5: a location of 3481 landed at 8703, off screen).  The plugin
; keeps that factor at this+FLD_UISCALE (set on every map load, and what
; scales the minimap itself), so the box size from GetExtents and the X/Y
; offsets (UI units, like FontSize, so they feel the same at any uiscale)
; are scaled up into pixels for the layout and the final location is
; divided back down.
co_position:
    movss   xmm4, [esi+FLD_UISCALE]      ; xmm4 = UI scale (pixels per UI unit)
    xorps   xmm6, xmm6
    comiss  xmm4, xmm6
    ja      .scale_ok
    movss   xmm4, [co_one]               ; unset (no map yet) -> 1:1
.scale_ok:
    movss   xmm7, [g_co_ew]              ; xmm7 = box width  in pixels
    mulss   xmm7, xmm4
    movss   xmm6, [g_co_eh]              ; xmm6 = box height in pixels
    mulss   xmm6, xmm4
    cmp     byte [g_co_ptr], 0
    je      .frame
    movss   xmm2, [esi+FLD_MOUSEX]       ; px = round(mouseX - ew/2 + 0.5)
    movss   xmm0, xmm7
    mulss   xmm0, [co_half]
    subss   xmm2, xmm0
    addss   xmm2, [co_half]
    cvtss2si eax, xmm2
    cvtsi2ss xmm2, eax
    divss   xmm2, xmm4                   ; -> UI units
    movss   [g_co_px], xmm2
    movss   xmm0, [esi+FLD_MOUSEY]       ; py = round(mouseY + gap)
    addss   xmm0, [co_ptr_gap]
    cvtss2si eax, xmm0
    cvtsi2ss xmm0, eax
    divss   xmm0, xmm4                   ; -> UI units
    movss   [g_co_py], xmm0
    ret
.frame:
    mov     edx, co_ins_round            ; edx = inset table for the whole routine (eax is reused below)
    test    byte [esi+FLD_FLAG], 1
    jz      .ins
    mov     edx, co_ins_square
.ins:
    movss   xmm1, [esi+8]                ; pixels-per-unit
    mulss   xmm1, [esi+0xa4]             ; * frame height (units) = quad H px
    movss   xmm0, [esi+4]                ; quad top (screen Y)
    movss   xmm5, xmm1
    mulss   xmm5, [edx]                  ; top margin px
    addss   xmm0, xmm5                   ; visible top
    movss   xmm5, xmm1
    mulss   xmm5, [edx+4]                ; top + bottom margins px
    subss   xmm1, xmm5                   ; visible height H'
    cvtsi2ss xmm3, dword [g_co_cy]       ; Y offset (signed, UI units like FontSize)
    mulss   xmm3, xmm4                   ;   -> pixels
    mov     eax, [g_co_va]
    cmp     eax, CO_VA_TOP
    je      .top
    cmp     eax, CO_VA_CENTER
    je      .center
    addss   xmm0, xmm1                   ; bottom: py = top + H - eh - Y
    subss   xmm0, xmm6
    subss   xmm0, xmm3
    jmp     .y_done
.center:
    subss   xmm1, xmm6                   ; py = top + (H - eh) * 0.5 + Y
    mulss   xmm1, [co_half]
    addss   xmm0, xmm1
    addss   xmm0, xmm3
    jmp     .y_done
.top:
    addss   xmm0, xmm3                   ; py = top + Y
.y_done:
    divss   xmm0, xmm4                   ; pixels -> UI units
    movss   [g_co_py], xmm0
    movss   xmm1, [esi+8]                ; pixels-per-unit
    mulss   xmm1, [esi+0xa0]             ; * frame width (units) = quad W px
    movss   xmm2, [esi]                  ; quad left (screen X)
    movss   xmm5, xmm1
    mulss   xmm5, [edx+8]                ; left margin px
    addss   xmm2, xmm5                   ; visible left
    movss   xmm5, xmm1
    mulss   xmm5, [edx+12]               ; left + right margins px
    subss   xmm1, xmm5                   ; visible width W'
    cvtsi2ss xmm3, dword [g_co_cx]       ; X offset (signed, UI units like FontSize)
    mulss   xmm3, xmm4                   ;   -> pixels
    mov     eax, [g_co_ha]
    cmp     eax, CO_HA_LEFT
    je      .left
    cmp     eax, CO_HA_RIGHT
    je      .right
    subss   xmm1, xmm7                   ; center: px = left + (W - ew) * 0.5 + X
    mulss   xmm1, [co_half]
    addss   xmm2, xmm1
    addss   xmm2, xmm3
    jmp     .x_done
.right:
    addss   xmm2, xmm1                   ; px = left + W - ew - X
    subss   xmm2, xmm7
    subss   xmm2, xmm3
    jmp     .x_done
.left:
    addss   xmm2, xmm3                   ; px = left + X
.x_done:
    divss   xmm2, xmm4                   ; pixels -> UI units
    movss   [g_co_px], xmm2
    ret

; co_render -- per-frame update, hooked into RenderImpl at 0x10071667. esi=this
co_render:
    pushad
    cmp     dword [g_co_memdelay], 0     ; "coords mem <frames>" countdown
    je      .nomem
    dec     dword [g_co_memdelay]
    jnz     .nomem
    mov     [g_co_this], esi
    call    co_memdump
.nomem:
    call    co_overlay
    popad
    mov     eax, [esi+0xd8]              ; displaced instruction
    ret

; co_overlay -- compute, format, place and draw the overlay (or hide it).
; esi=this; clobbers everything, so callers wrap it in pushad/popad.  Reached
; from co_render (RenderImpl's tail) and, while the game map is open and the
; minimap draw is being skipped, from cave_mapgate.  Pointer mode (g_co_ptr)
; is "map open and FollowOnMap": the text is then the map pixel + grid cell
; under the pointer (via the calibrated map rect) and co_position anchors
; the box to the pointer.
co_overlay:
    mov     al, [g_co_mapopen]
    and     al, [g_co_follow]
    mov     [g_co_ptr], al
    cmp     byte [g_co_on], 0
    je      .hide
    mov     eax, [g_co_label]
    test    eax, eax
    je      .done
    ; player entity -> map-space coords, exactly as the stock dot placement
    ; (1006e140) does it: entity = core->entities[core->player->index],
    ; FUN_map_coords(core+0x10, &out, entity).
    xor     eax, eax
    mov     [g_co_map], eax
    mov     [g_co_map+4], eax
    mov     edx, [esi+FLD_CORE]          ; core context
    mov     eax, [edx+0x2c]
    mov     ecx, [eax+4]                 ; player entity index
    mov     eax, [edx+0x24]              ; entity array
    test    eax, eax
    jz      .noent
    lea     ebx, [ecx-1]
    cmp     ebx, 0x8fe                   ; 1 <= index <= 0x8ff
    ja      .noent
    mov     eax, [eax+ecx*4]             ; player entity
    test    eax, eax
    jz      .noent
    push    eax                          ; entity
    push    g_co_map                     ; &out[2]
    lea     ecx, [edx+0x10]              ; map-data object inside the core context
    call    FUN_map_coords
.noent:
    cmp     byte [g_co_ptr], 0
    je      .player
    ; pointer mode: the map-image pixel under the pointer, through the
    ; calibrated screen rect of the 512 px image (MapX/MapY/MapW/MapH from
    ; co_mapcal): px = (mouse - left) * 512 / width, truncated like the client
    cmp     dword [g_co_mapw], 0
    jle     .uncal
    cmp     dword [g_co_maph], 0
    jle     .uncal
    movss   xmm0, [esi+FLD_MOUSEX]
    cvtsi2ss xmm1, dword [g_co_mapx]
    subss   xmm0, xmm1
    mulss   xmm0, [co_f512]
    cvtsi2ss xmm1, dword [g_co_mapw]
    divss   xmm0, xmm1
    cvttss2si eax, xmm0
    mov     [g_co_x], eax
    movss   xmm0, [esi+FLD_MOUSEY]
    cvtsi2ss xmm1, dword [g_co_mapy]
    subss   xmm0, xmm1
    mulss   xmm0, [co_f512]
    cvtsi2ss xmm1, dword [g_co_maph]
    divss   xmm0, xmm1
    cvttss2si eax, xmm0
    mov     [g_co_y], eax
    jmp     .grid
.uncal:
    push    esi
    mov     esi, s_uncal                 ; no rect yet: tell the user what to run
    mov     edi, g_co_buf
    call    co_strcpy
    pop     esi
    jmp     .text
.player:
    cvttss2si eax, [g_co_map]            ; map X -> int (truncate, like the client)
    mov     [g_co_x], eax
    cvttss2si eax, [g_co_map+4]          ; map Y -> int
    mov     [g_co_y], eax
.grid:
    mov     eax, [g_co_x]                ; grid column -> letter
    sub     eax, CO_ORIGIN               ; trunc((px-16)/32) == trunc((trunc(px)-16)/32)
    mov     ebx, CO_CELL
    cdq
    idiv    ebx                          ; idiv truncates toward zero, as the client does
    test    eax, eax
    jns     .c1
    xor     eax, eax
.c1:
    cmp     eax, 25
    jle     .c2
    mov     eax, 25
.c2:
    add     eax, 'A'
    mov     [g_co_gl], al
    mov     eax, [g_co_y]                ; grid row -> number
    sub     eax, CO_ORIGIN
    mov     ebx, CO_CELL
    cdq
    idiv    ebx
    inc     eax
    mov     [g_co_gn], eax
    call    co_build
.text:
    mov     eax, [g_co_label]            ; SetVisible(1)
    push    1
    push    eax
    mov     edx, [eax]
    call    [edx+4]
    mov     eax, [g_co_label]            ; SetText(buf)
    push    g_co_buf
    push    eax
    mov     edx, [eax]
    call    [edx]
    mov     ecx, [g_co_label]            ; rasterize the new text now so the sizes below are current
    call    co_hook_update
    mov     eax, [g_co_label]            ; GetSize(&w, &h) of the text just set
    push    g_co_h
    push    g_co_w
    push    eax
    mov     edx, [eax]
    call    [edx+0x34]
    mov     eax, [g_co_label]            ; GetExtents(&w, &h): the background box
    push    g_co_eh
    push    g_co_ew
    push    eax
    mov     edx, [eax]
    call    [edx+0x30]
    call    co_position                  ; -> g_co_px / g_co_py
    mov     eax, [g_co_label]            ; SetPosition(x, y) -- floats BY VALUE
    push    dword [g_co_py]
    push    dword [g_co_px]
    push    eax
    mov     edx, [eax]
    call    [edx+0x28]
    ; Draw it ourselves, on top of everything RenderImpl drew: rebuild the
    ; vertices for the new location, draw, then clear the draw-pass flag so
    ; the engine's own text pass (which runs before OnRender) skips it.
    cmp     dword [g_co_hk_draw], 0
    je      .done
    cmp     byte [g_co_hook_on], 0
    je      .done
    mov     ecx, [g_co_label]
    call    co_hook_update
    mov     eax, [g_co_label]
    mov     byte [eax+EL_DRAWVIS], 1     ; the draw routine requires it (the update only sets it when dirty)
    mov     ecx, eax
    call    [g_co_hk_draw]
    mov     eax, [g_co_label]
    mov     byte [eax+EL_DRAWVIS], 0
    jmp     .done
.hide:
    mov     eax, [g_co_label]
    test    eax, eax
    je      .done
    push    0
    push    eax
    mov     edx, [eax]
    call    [edx+4]                      ; SetVisible(0)
.done:
    ret

; co_hook_update -- ecx = element: Hook.dll's element update (no-op when the
; routine was not resolved or nothing is dirty)
co_hook_update:
    cmp     dword [g_co_hk_update], 0
    je      .r
    call    [g_co_hk_update]
.r:
    ret

; =====================================================================
;  The game's full-screen map: hide the minimap (HideOnMap) and/or move the
;  overlay to the pointer (FollowOnMap).
;  cave_mapgate replaces RenderImpl's `cmp byte [esi+0x238],0` (hook at
;  0x10070bbc, followed by the stock `jz epilogue`).  It sets g_co_mapopen
;  for the frame (when either setting needs it), then:
;    map open + HideOnMap: draw the overlay here if it should follow the
;      pointer (RenderImpl's tail, where co_render lives, is about to be
;      skipped), and return with ZF set so the stock jz skips the whole
;      minimap draw.  Flags survive `ret`.
;    otherwise: the displaced compare; RenderImpl draws as usual and
;      co_render places the overlay at the pointer or the frame.
; =====================================================================
cave_mapgate:
    pushad
    mov     byte [g_co_mapopen], 0
    cmp     byte [g_co_hidemap], 0
    jne     .check
    cmp     byte [g_co_follow], 0
    je      .skip
.check:
    call    co_ffx_init
    call    co_map_open
    mov     [g_co_mapopen], al
.skip:
    popad
    cmp     byte [g_co_mapopen], 0
    je      .normal
    cmp     byte [g_co_hidemap], 0
    je      .normal
    cmp     byte [esi+FLD_LOADED], 0     ; no map loaded: nothing to draw (ZF already set)
    je      .hide
    pushad
    call    co_overlay                   ; pointer mode when FollowOnMap, else hidden with the minimap
    popad
.hide:
    cmp     al, al                       ; ZF = 1 -> the stock jz takes the epilogue
    ret
.normal:
    cmp     byte [esi+FLD_LOADED], 0     ; displaced instruction
    ret

; co_ffx_init -- once: g_co_ffx = FFXiMain.dll base when the guard bytes at
; FFX_GUARD_RVA match this client (push "menu    mapframe"; mov ecx, manager),
; else 0 (feature silently off).
co_ffx_init:
    cmp     byte [g_co_ffx_done], 0
    jne     .r
    push    ws_ffximain
    call    [IAT_GetModuleHandleW]
    test    eax, eax
    jz      .r                           ; not loaded yet: retry next frame
    mov     byte [g_co_ffx_done], 1
    cmp     byte [eax+FFX_GUARD_RVA], 0x68
    jne     .r
    mov     ecx, [eax+FFX_GUARD_RVA+1]
    sub     ecx, eax
    cmp     ecx, FFX_NAME_RVA
    jne     .r
    cmp     byte [eax+FFX_GUARD_RVA+5], 0xb9
    jne     .r
    mov     ecx, [eax+FFX_GUARD_RVA+6]
    sub     ecx, eax
    cmp     ecx, FFX_MGR_RVA
    jne     .r
    mov     [g_co_ffx], eax
.r:
    ret

; co_map_find -- eax = the "mapframe" menu object, or 0.  Walks the manager's
; list the way the game's FindMenu (024edc10 in the dump) does: node -> next,
; skip dead nodes, compare 16 bytes at [[item+4]+0x46] with the game's own
; name constant.  Clobbers ebx, ecx, edx, esi.
co_map_find:
    mov     eax, [g_co_ffx]
    test    eax, eax
    jz      .none
    mov     esi, eax
    add     esi, FFX_NAME_RVA
    mov     edx, [eax+FFX_MGR_RVA]       ; head node
.loop:
    test    edx, edx
    jz      .none
    cmp     byte [edx+MNODE_DEAD], 0
    jne     .next
    mov     ecx, [edx+MNODE_ITEM]
    test    ecx, ecx
    jz      .next
    mov     ebx, [ecx+MENU_HDR]
    test    ebx, ebx
    jz      .next
    mov     eax, [ebx+MHDR_NAME]
    cmp     eax, [esi]
    jne     .next
    mov     eax, [ebx+MHDR_NAME+4]
    cmp     eax, [esi+4]
    jne     .next
    mov     eax, [ebx+MHDR_NAME+8]
    cmp     eax, [esi+8]
    jne     .next
    mov     eax, [ebx+MHDR_NAME+12]
    cmp     eax, [esi+12]
    jne     .next
    mov     eax, ecx
    ret
.next:
    mov     edx, [edx+MNODE_NEXT]
    jmp     .loop
.none:
    xor     eax, eax
    ret

; co_map_open -- al = 1 when the map window is open.  Confirmed in game
; (2026-10-21, `coords debug`): the mapframe object is created when the map
; opens and destroyed when it closes (absent from the list while closed),
; with state 0 and byte +0x6e = 0 while shown; so "exists and not closed".
co_map_open:
    call    co_map_find
    test    eax, eax
    jz      .no
    cmp     dword [eax+MENU_STATE], 0xe
    je      .no
    mov     al, 1
    ret
.no:
    xor     al, al
    ret

; cave_unload -- called from FfxiDB::OnUnload (hook at 0x1006a476, displacing
; "mov word [ecx+0x380],0").  Deletes the overlay element through the text
; collection the same way the stock code deletes "__FFXIDB_MAP_LABEL__" a few
; instructions later; without this the text outlives the plugin.  ecx=this.
; The stock code expects eax=[this+0x378] after the displaced instruction.
cave_unload:
    push    ecx
    push    edx
    mov     eax, [ecx+0x378]
    mov     eax, [eax+4]                 ; text service
    push    eax
    mov     edx, [eax]
    call    [edx+0x10]                   ; -> text collection
    push    co_name
    push    eax
    mov     edx, [eax]
    call    [edx+0x10]                   ; Delete("__FFXIDB_COORDS__")
    mov     dword [g_co_label], 0
    mov     dword [g_co_hk_update], 0
    mov     dword [g_co_hk_draw], 0
    pop     edx
    pop     ecx
    mov     word [ecx+0x380], 0          ; displaced instruction
    mov     eax, [ecx+0x378]             ; restore eax as the stock prologue left it
    ret

; =====================================================================
;  data
; =====================================================================
align 16
abs_mask:     dd 0x7fffffff, 0x7fffffff, 0x7fffffff, 0x7fffffff
sq_key:       db "Square", 0, 0
str_square:   db "square", 0
str_sq:       db "sq", 0

; --- coordinate overlay state/constants ---
co_half:      dd 0x3f000000              ; 0.5
co_one:       dd 0x3f800000              ; 1.0
; visible-frame margins as fractions of the quad: top, top+bottom, left, left+right
co_ins_round: dd 0.0766129, 0.1532258, 0.0766129, 0.1532258       ; stock ring art (res 101): solid line rows/cols 19..228 of 248 -> 19/248, 38/248
co_ins_square: dd SQ_INS_T, SQ_INS_TB, SQ_INS_L, SQ_INS_LR         ; square art, measured by the patcher
g_co_size:    dd 0x41400000              ; font size (FontSize, default 12.0)
g_co_on:      db 0                        ; Coords enabled
g_co_gl:      db 0                        ; grid letter
g_co_label:   dd 0                        ; text element
g_co_x:       dd 0
g_co_y:       dd 0
g_co_gn:      dd 0                        ; grid number
g_co_px:      dd 0
g_co_py:      dd 0
g_co_map:     dd 0, 0                     ; player map-space X/Y from FUN_map_coords
g_co_w:       dd 0                        ; text width  (GetSize)
g_co_h:       dd 0                        ; text height (GetSize)
g_co_ew:      dd 0                        ; background box width  (GetExtents)
g_co_eh:      dd 0                        ; background box height (GetExtents)
g_co_va:      dd CO_VA_BOTTOM             ; VAlign: 0 bottom / 1 top / 2 center
g_co_ha:      dd CO_HA_CENTER             ; HAlign: 0 center / 1 left / 2 right
g_co_hk_update: dd 0                      ; Hook.dll text element update routine (absolute, run-time)
g_co_hk_draw:   dd 0                      ; Hook.dll text element draw routine (absolute, run-time)
g_co_hook_on:   db 1                      ; "coords hook on|off": draw on top ourselves (1) or let the engine (0)
g_co_hidemap:   db 1                      ; HideOnMap setting
g_co_follow:    db 1                      ; FollowOnMap setting: overlay follows the pointer while the map is open
g_co_mapopen:   db 0                      ; this frame: the game map window is open (cave_mapgate)
g_co_ptr:       db 0                      ; this frame: pointer mode (map open and FollowOnMap)
align 4
g_co_mapx:      dd 0                      ; MapX/MapY/MapW/MapH: screen rect (px) of the 512 px map image in
g_co_mapy:      dd 0                      ;   the game's full-screen map window; 0 width/height = not calibrated
g_co_mapw:      dd 0
g_co_maph:      dd 0
co_map_vars:    dd g_co_mapx, g_co_mapy, g_co_mapw, g_co_maph   ; indexed by setting index - 11
g_cal_n:        dd 0                      ; mapcal samples taken so far (0 or 1)
g_cal:          dd 0, 0, 0, 0             ; sample 1: mouse x, mouse y, map px, map py (floats)
                dd 0, 0, 0, 0             ; sample 2
co_f512:        dd 0x44000000             ; 512.0
co_f32:         dd 0x42000000             ; 32.0
g_co_ffx_done:  db 0                      ; co_ffx_init ran against a loaded FFXiMain.dll
align 4
g_co_ffx:       dd 0                      ; FFXiMain.dll base when the guard matched, else 0
align 4
g_co_buf:     times 48 db 0
co_pad:       dd 0x40800000              ; 4.0 px background border around the text
co_ptr_gap:   dd 0x41a00000              ; 20.0 px from the pointer hotspot down to the box top (clears the arrow)
g_co_fg:      dd 0xffffffff              ; text colour ARGB (TextColor)
g_co_bg:      dd 0xa0202020              ; background colour ARGB (BackgroundColor)
g_co_tmp:     dd 0
g_co_cx:      dd 0                        ; X: signed px offset from the HAlign edge (see co_position)
g_co_cy:      dd 0                        ; Y: signed px offset from the VAlign edge (see co_position)
g_co_sizei:   dd 12                       ; FontSize as an int (for show/save)
g_co_ok:      db 0                        ; last parse succeeded
align 4
g_co_this:    dd 0                        ; plugin object, for co_print
g_co_ki:      dd 0                        ; command: selected setting index
g_co_i:       dd 0                        ; loop counter (show all / save)
; setting table: canonical name, name length, setter (esi=value, ecx=len)
co_key_tab:   dd kd_enabled, 7, co_set_enabled
              dd kd_font, 4, co_set_font
              dd kd_fontsize, 8, co_set_fontsize
              dd kd_textcolor, 9, co_set_textcolor
              dd kd_bgcolor, 15, co_set_bgcolor
              dd kd_x, 1, co_set_x
              dd kd_y, 1, co_set_y
              dd kd_valign, 6, co_set_valign
              dd kd_halign, 6, co_set_halign
              dd kd_hideonmap, 9, co_set_hideonmap
              dd kd_followonmap, 11, co_set_followonmap
              dd kd_mapx, 4, co_set_mapv
              dd kd_mapy, 4, co_set_mapv
              dd kd_mapw, 4, co_set_mapv
              dd kd_maph, 4, co_set_mapv
              dd 0, 0, 0
co_va_names:  dd s_bottom, s_top, s_center   ; indexed by g_co_va
co_ha_names:  dd s_center, s_left, s_right   ; indexed by g_co_ha
kd_coords:    db "Coords", 0
kd_enabled:   db "Enabled", 0
kd_font:      db "Font", 0
kd_fontsize:  db "FontSize", 0
kd_textcolor: db "TextColor", 0
kd_bgcolor:   db "BackgroundColor", 0
kd_x:         db "X", 0
kd_y:         db "Y", 0
kd_valign:    db "VAlign", 0
kd_halign:    db "HAlign", 0
kd_hideonmap: db "HideOnMap", 0
kd_followonmap: db "FollowOnMap", 0
kd_mapx:      db "MapX", 0
kd_mapy:      db "MapY", 0
kd_mapw:      db "MapW", 0
kd_maph:      db "MapH", 0
s_mapcal:     db "mapcal", 0
s_reset:      db "reset", 0
s_uncal:      db "coords: run mapcal", 0
s_dbg_rect:   db "co dbg: map rect x y w h cal_n gx gy: ", 0
msg_cal1:     db "FFXIDB: mapcal point 1 taken. Hover a second point (another cell corner or your marker) and run mapcal again.", 0
msg_cal_close: db "FFXIDB: mapcal points too close or reversed; use points at least one cell apart in both directions.", 0
msg_cal_reset: db "FFXIDB: mapcal reset.", 0
msg_cal_bad:  db "FFXIDB: mapcal usage: 'coords mapcal' with the pointer on your own marker, or 'coords mapcal <L-N>' with it on the top-left corner of that grid cell.", 0
msg_cal_done: db "FFXIDB: mapcal done, map image rect (MapX MapY MapW MapH): ", 0
s_top:        db "top", 0
s_bottom:     db "bottom", 0
s_center:     db "center", 0
s_left:       db "left", 0
s_right:      db "right", 0
s_true:       db "true", 0
s_false:      db "false", 0
s_on:         db "on", 0
s_off:        db "off", 0
s_debug:      db "debug", 0
s_mem:        db "mem", 0
s_mem_hdr:    db "co mem: luacore ffximain ctx menu: ", 0
s_mem_ln:     db "co mem ", 0
g_co_m0:      dd 0
g_co_m1:      dd 0
g_co_m2:      dd 0
g_co_m3:      dd 0
g_co_memdelay: dd 0                      ; frames until the delayed "coords mem" dump (0 = off)
msg_mem_armed: db "FFXIDB: coords mem armed; open the map and wait.", 0
ws_luacore:   dw __utf16__("LuaCore.dll"), 0
ws_kernel32:  dw __utf16__("kernel32.dll"), 0
s_VirtualQuery: db "VirtualQuery", 0
s_CreateFileA:  db "CreateFileA", 0
s_WriteFile:    db "WriteFile", 0
s_CloseHandle:  db "CloseHandle", 0
s_dumpimg:    db "dumpimg", 0
s_dumppath:   db "C:\ffximain_dump.bin", 0
s_dump_done:  db "co dumpimg: wrote C:\ffximain_dump.bin, base end: ", 0
s_dump_fail:  db "FFXIDB: dumpimg failed (kernel32 lookup or CreateFile).", 0
s_find:       db "find", 0
s_ptrs:       db "ptrs", 0
s_find_hit:   db "co find ", 0
s_find_done:  db "co find: hits ", 0
s_ptr_hit:    db "co ptrs img+", 0
s_ptrs_done:  db "co ptrs: hits ", 0
s_img:        db "img+", 0
s_heap:       db "heap: ", 0
align 4
g_k32_vq:     dd 0                      ; kernel32!VirtualQuery
g_k32_cf:     dd 0                      ; kernel32!CreateFileA
g_k32_wf:     dd 0                      ; kernel32!WriteFile
g_k32_ch:     dd 0                      ; kernel32!CloseHandle
co_k32_tab:   dd s_VirtualQuery, g_k32_vq, s_CreateFileA, g_k32_cf, s_WriteFile, g_k32_wf, s_CloseHandle, g_k32_ch, 0, 0
g_zero:       times 4096 db 0           ; zero page for unreadable gaps in dumpimg
g_co_rnext:   dd 0                      ; end of the region VirtualQuery last described
g_mbi:        times 28 db 0             ; MEMORY_BASIC_INFORMATION
ws_ffximain:  dw __utf16__("FFXiMain.dll"), 0
s_hook:       db "hook", 0
s_dbg_el:     db "co dbg: el vt upd drw hook: ", 0
s_dbg_fl:     db "co dbg: alive vis e0-e3 tw th lx ly dev tex: ", 0
s_dbg_pl:     db "co dbg: px py w h ew eh: ", 0
s_dbg_fr:     db "co dbg: fx fy ppu fw fh dev va cy on: ", 0
s_dbg_map:    db "co dbg: ffx map 10 34 6e 70 75 focus hide open follow ptr mx my: ", 0
msg_hook_on:  db "FFXIDB: coords drawn by the cave (hook on).", 0
msg_hook_off: db "FFXIDB: coords drawn by the engine (hook off).", 0
s_colon:      db ": ", 0
g_co_empty:   db 0
msg_hdr:      db "FFXIDB coords:", 0
msg_unknown:  db "FFXIDB: unknown coords setting. Settings: enabled, font, fontsize, textcolor, backgroundcolor, x, y, valign, halign, hideonmap, followonmap, mapx, mapy, mapw, maph; or 'mapcal [<L-N>|reset]'.", 0
msg_bad:      db "FFXIDB: invalid value for that coords setting.", 0
g_co_out:     times 256 db 0             ; chat line being built
g_co_val:     times 80 db 0              ; one setting as text
g_co_join:    times 80 db 0              ; command value (tokens joined)
align 4
g_co_fontlist: dd STR_CONSOLAS, STR_ARIAL, 0, 0   ; SetFont list; [0] -> g_co_font when Font is set
g_co_font:    times 64 db 0              ; copy of the Font setting (C string)
co_name:      db "__FFXIDB_COORDS__", 0
str_coords:   db "coords", 0
str_co:       db "co", 0

; co_help -- the stock //ffxidb help text plus the square and coords lines.
; The stock code copies a fixed 0x43f bytes from .rdata (rep movsd + movsw +
; movsb) in OnLoad and in the help getter; the patcher repoints both copies
; here and rewrites their four length constants (see HELP_SITES).  The
; length must stay 3 mod 4 for the movsw/movsb tail, hence the padding.
co_help:
    db "    \cs(255,255,255)p|pos|position <x> <y>\cr - Sets the minimap x and y positions.", 10
    db "    \cs(255,255,255)px|posx|positionx <x>\cr - Sets the minimap x position.", 10
    db "    \cs(255,255,255)py|posy|positiony <y>\cr - Sets the minimap y position.", 10
    db "    \cs(255,255,255)sc|scale <factor>\cr - Sets the minimap scale factor. For example, 1 for 1.0x scale (default).", 10
    db "    \cs(255,255,255)z|zoom <percentage>\cr - Sets the minimap zoom between 0 and 1000, inclusive.", 10
    db "    \cs(255,255,255)z+|z-|zoom+|zoom-\cr - Increases (+) or reduces (-) the minimap zoom by 10.", 10
    db "    \cs(255,255,255)o|opacity <percentage>\cr - Sets the minimap's opacity between 0 and 100, inclusive.", 10
    db "    \cs(255,255,255)r|reload\cr - Reloads the settings file.", 10
    db "    \cs(255,255,255)pc|npc|mob|marker\cr - Toggles visibility of entities of the specified type.", 10
    db "    \cs(255,255,255)rn|range <radius> [<red> <green> <blue>]\cr - Defines a new range to show on the map.", 10
    db "    \cs(255,255,255)drn|delete-range <radius>\cr - Deletes a previously defined range.", 10
    db "    \cs(255,255,255)tl|target-line\cr - Toggles target line visibility on the minimap.", 10
    db "    \cs(255,255,255)sq|square\cr - Toggles the square minimap frame.", 10
    db "    \cs(255,255,255)co|coords [<setting> [<value>]]\cr - Shows or sets the coordinate overlay: enabled, font, fontsize, textcolor, backgroundcolor, x, y, valign, halign, hideonmap, followonmap, mapx, mapy, mapw, maph.", 10
    db "    \cs(255,255,255)co|coords mapcal [<L-N>|reset]\cr - Calibrates the full-screen map for pointer coordinates (two samples)."
    times ((3 - (($ - co_help) % 4)) + 4) % 4 db ' '
co_help_end:
    db 0

align 4
sprite_frame: times 0x2c db 0         ; 11-dword sprite struct (square frame)
sprite_mask:  times 0x2c db 0         ; 11-dword sprite struct (square mask)
tmp_sprite:   times 0x2c db 0         ; scratch output of FUN_sprite_create

align 4
png_frame:     incbin PNG_FRAME
png_frame_end:
png_frame_len  equ png_frame_end - png_frame
align 4
png_mask:      incbin PNG_MASK
png_mask_end:
png_mask_len   equ png_mask_end - png_mask
