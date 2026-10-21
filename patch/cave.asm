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
%define FUN_xml_text_ctor STOCK(0x013990)   ; thiscall(ecx=temp, const char* text) TiXmlText stack temp -> eax=temp
%define FUN_xml_insert    STOCK(0x076110)   ; thiscall(ecx=parent, const TiXmlNode* temp) InsertEndChild (clones) -> eax=node
%define FUN_xml_elem_dtor STOCK(0x075910)   ; thiscall(ecx=temp)       ~TiXmlElement body
%define FUN_xml_attr_dtor STOCK(0x03aa70)   ; thiscall(ecx=temp+0x40)  ~TiXmlAttributeSet
%define FUN_xml_node_dtor STOCK(0x0761e0)   ; thiscall(ecx=temp)       ~TiXmlNode
%define VT_XML_ELEM       STOCK(0x0b7294)   ; TiXmlElement vftable (stored before destroying a temp, as the stock does)
%define VT_XML_TEXT       STOCK(0x0b018c)   ; TiXmlText vftable
%define STR_CONSOLAS      STOCK(0x0ad074)   ; "Consolas" (stock .rdata, first entry of the engine font list)
%define STR_ARIAL         STOCK(0x0ad080)   ; "Arial"    (its fallback)

; ---- object field offsets ----
%define FLD_FACT   0x210
%define FLD_MASK   0x0dc
%define FLD_FRAME  0x108
%define FLD_LOADED 0x238          ; 'map loaded' byte, stored unconditionally
%define FLD_FLAG   0x383
%define FLD_CORE   0x230          ; core/render context pointer
%define SETTINGS_OFF 0xb8         ; settings tree inside the core context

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
    cmp     dword [g_co_i], 7
    jb      .co_sa
    jmp     R_cmd_done
.co_unknown:
    mov     eax, msg_unknown
    call    co_print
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
    cmp     byte [g_lt_init], 0
    jne     .inited
    mov     byte [esi+FLD_FLAG], 0    ; first load only: round until ApplySettings runs
    mov     byte [g_lt_init], 1
.inited:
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
    push    400
    push    eax
    mov     edx, [eax]
    call    [edx+0x14]                   ; SetWeight (normal)
    call    co_style                     ; font, size, colours, background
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
;  <BackgroundColor/><X/><Y/></Coords> nested under <global> (or a character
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

co_set_x:
    call    co_parse_pos
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_cx], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_set_y:
    call    co_parse_pos
    cmp     byte [g_co_ok], 0
    je      .bad
    mov     [g_co_cy], eax
    xor     eax, eax
    ret
.bad:
    mov     eax, 2
    ret

co_parse_pos:                         ; esi=ptr, ecx=len -> eax (-1 = auto); g_co_ok
    mov     byte [g_co_ok], 1
    cmp     ecx, 4
    jne     .n1
    mov     edi, s_auto
    call    co_ieq
    test    al, al
    jz      .num
    jmp     .auto
.n1:
    cmp     ecx, 2
    jne     .num
    cmp     word [esi], '-1'
    jne     .num
.auto:
    mov     eax, -1
    ret
.num:
    mov     eax, esi
    call    co_parse_int
    test    eax, eax
    jns     .ok
    mov     byte [g_co_ok], 0
.ok:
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

; co_show_line -- eax=index: prints "  Name: value" (X/Y add " (auto)" for -1)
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
    cmp     ebx, 5
    jb      .p
    mov     eax, [g_co_cx]
    je      .c
    mov     eax, [g_co_cy]
.c:
    cmp     eax, -1
    jne     .p
    mov     esi, s_auto_sfx
    call    co_strcpy
.p:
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
; [ebx+0x90] = TiXmlText temp (0x40 bytes).
co_save_block:
    sub     esp, 0xd0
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
    cmp     dword [g_co_i], 7
    jb      .k
    add     esp, 0xd0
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
    call    FUN_xml_text_ctor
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

; co_position -- fill g_co_px/g_co_py (floats). esi=this.  Each axis uses the
; CoordX/CoordY literal when it is >= 0, otherwise the automatic placement:
; horizontally centered on the map, just below the frame.  Called inside
; co_render's pushad, so eax is free.
co_position:                             ; needs g_co_w filled by GetSize
    mov     eax, [g_co_cy]
    test    eax, eax
    js      .auto_y
    cvtsi2ss xmm0, eax
    jmp     .y_done
.auto_y:
    movss   xmm0, [esi+0x24]             ; map diameter (units)
    mulss   xmm0, [esi+8]                ; * pixels-per-unit
    mulss   xmm0, [co_half]              ; radius = *0.5
    mulss   xmm0, [co_framek]            ; frame reaches a bit past the map
    addss   xmm0, [co_margin]
    addss   xmm0, [esi+0x20]             ; + center Y
.y_done:
    movss   [g_co_py], xmm0
    mov     eax, [g_co_cx]
    test    eax, eax
    js      .auto_x
    cvtsi2ss xmm2, eax
    jmp     .x_done
.auto_x:
    movss   xmm1, [g_co_w]               ; measured text width (GetSize)
    mulss   xmm1, [co_half]              ; half the text width
    movss   xmm2, [esi+0x1c]             ; center X
    subss   xmm2, xmm1
.x_done:
    movss   [g_co_px], xmm2
    ret

; co_render -- per-frame update, hooked into RenderImpl at 0x10071667. esi=this
co_render:
    pushad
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
    cvttss2si eax, [g_co_map]            ; map X -> int (truncate, like the client)
    mov     [g_co_x], eax
    cvttss2si eax, [g_co_map+4]          ; map Y -> int
    mov     [g_co_y], eax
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
    mov     eax, [g_co_label]            ; GetSize(&w, &h) of the text just set
    push    g_co_h
    push    g_co_w
    push    eax
    mov     edx, [eax]
    call    [edx+0x34]
    call    co_position                  ; -> g_co_px / g_co_py
    mov     eax, [g_co_label]            ; SetPosition(x, y) -- floats BY VALUE
    push    dword [g_co_py]
    push    dword [g_co_px]
    push    eax
    mov     edx, [eax]
    call    [edx+0x28]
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
    popad
    mov     eax, [esi+0xd8]              ; displaced instruction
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
    mov     byte [g_lt_init], 0          ; next load behaves like a fresh image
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
co_framek:    dd 0x3fa00000              ; 1.25 (frame extends past the map)
co_margin:    dd 0x41200000              ; 10.0 px gap below the frame
g_co_size:    dd 0x41400000              ; font size (FontSize, default 12.0)
g_co_on:      db 0                        ; Coords enabled
g_lt_init:    db 0                        ; cave_loadtex has run once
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
g_co_buf:     times 48 db 0
co_pad:       dd 0x40800000              ; 4.0 px background border around the text
g_co_fg:      dd 0xffffffff              ; text colour ARGB (TextColor)
g_co_bg:      dd 0xa0202020              ; background colour ARGB (BackgroundColor)
g_co_tmp:     dd 0
g_co_cx:      dd -1                       ; X (screen px) or -1 = auto
g_co_cy:      dd -1                       ; Y (screen px) or -1 = auto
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
              dd 0, 0, 0
kd_coords:    db "Coords", 0
kd_enabled:   db "Enabled", 0
kd_font:      db "Font", 0
kd_fontsize:  db "FontSize", 0
kd_textcolor: db "TextColor", 0
kd_bgcolor:   db "BackgroundColor", 0
kd_x:         db "X", 0
kd_y:         db "Y", 0
s_true:       db "true", 0
s_false:      db "false", 0
s_on:         db "on", 0
s_off:        db "off", 0
s_auto:       db "auto", 0
s_colon:      db ": ", 0
s_auto_sfx:   db " (auto)", 0
g_co_empty:   db 0
msg_hdr:      db "FFXIDB coords:", 0
msg_unknown:  db "FFXIDB: unknown coords setting. Settings: enabled, font, fontsize, textcolor, backgroundcolor, x, y.", 0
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
    db "    \cs(255,255,255)co|coords [<setting> [<value>]]\cr - Shows or sets the coordinate overlay: enabled, font, fontsize, textcolor, backgroundcolor, x, y."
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
