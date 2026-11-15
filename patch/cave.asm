; =====================================================================
; cave.asm -- the shim between FFXIDB.dll and ffxidb_rs.dll
;
; Assembled by patch_ffxidb.py with NASM (-f bin) at the load address of a
; new section (.sqmod) appended to the DLL. The hook sites in .text (see the
; HOOK_SITES table in the patcher) branch to the labels below. Nothing here
; decides anything: each stub saves what the stock code needs, calls one slot
; of the Rust DLL's table (rs_api.inc), then re-runs the instructions the
; hook displaced and resumes. Every feature, parser, format and lookup lives
; in rust/ -- see docs/architecture.md for the line between the two.
;
; What has to stay in assembly, and why:
;   * the stubs themselves: the stock code expects specific registers and
;     flags at each site, and the displaced instructions must be replayed;
;   * rs_load: finding and loading ffxidb_rs.dll (nothing else can);
;   * cave_dotclip: an in-window hook in the middle of an SSE computation
;     with live xmm registers; a call out would clobber them;
;   * co_help: the stock help copy has its length baked into immediates the
;     patcher rewrites, so the text must be at a fixed address at patch time.
;
; Register discipline: stdcall slots preserve ebx/esi/edi/ebp and clobber
; eax/ecx/edx and the xmm registers. A stub that may run with live ecx/edx
; saves them; every stub runs at a call boundary of the stock code (or is
; wrapped in pushad/popad), where the xmm registers are dead by ABI.
;
; Relocation: the DLL never loads at its preferred base, so the patcher
; relocates every absolute dword here. Addresses inside the stock image must
; be written STOCK(off) so the patcher can see them (docs/patching.md).
; =====================================================================

bits 32
org CAVE_VA

%include "rs_api.inc"

%define STOCK(off) (IMAGE_BASE + (off))
; The patcher finds every stock address by signature (patch_ffxidb.py,
; RETURNS and IMPORTS) and passes it in as RVA_<name>; nothing here is
; hard-coded to a plugin build. The values in comments are 1.2.3.17's.
%define IAT_GetModuleHandleW STOCK(RVA_IAT_GetModuleHandleW) ; kernel32!GetModuleHandleW import slot (stdcall, 1 arg) (100830ac)
%define IAT_GetProcAddress   STOCK(RVA_IAT_GetProcAddress)   ; kernel32!GetProcAddress import slot (stdcall, 2 args) (100830b0)

; ---- FfxiDB object fields the stubs touch (docs/plugin-internals.md) ----
%define FLD_MASK    0x0dc   ; circular mask sprite (dword 0 = texture)
%define FLD_FRAME   0x108   ; ring frame sprite
%define FLD_CORE    0x230   ; core/render context (console service at +8)
%define FLD_LOADED  0x238   ; 'map loaded' byte
%define FLD_FLAG    0x383   ; square-mode flag (added by the patch; was padding)

; ---- return addresses (continue original code) ----
%define R_dotclip     STOCK(RVA_R_dotclip) ; after the distance/radius compare setup (1006e758)
%define R_cmd_orig    STOCK(RVA_R_cmd_orig) ; original "unknown subcommand" handler body (1006ff4a)
%define R_cmd_done    STOCK(RVA_R_cmd_done) ; dispatcher success epilogue (sets al=1, returns) (10070054)
%define R_load_next   STOCK(RVA_R_load_next) ; settings loader: advance to the next sibling node (1003ad9d)
%define R_load_cont   STOCK(RVA_R_load_cont) ; settings loader: continue with the element's first child (ecx) (1003ac76)
%define R_mouse_cont  STOCK(RVA_R_mouse_cont) ; MouseImpl: after its first three instructions (10071a36)
%define R_pan_cont    STOCK(RVA_R_pan_cont) ; RenderImpl: after the SetRenderState call that follows the centre store (1007016e)
%define R_hover_cont  STOCK(RVA_R_hover_cont) ; dot drawer: after the displaced load of the label element (1006eb05)
%define R_hover_skip  STOCK(RVA_R_hover_skip) ; dot drawer: past the stock hover label (its closing SetRenderState) (1006ec09)
%define R_radius_cont STOCK(RVA_R_radius_cont) ; dot drawer: after the hover radius is scaled by the pixels per unit (1006eaf2)

%define PATH_WCHARS    260            ; g_path capacity (MAX_PATH), UTF-16 units
%define DLLNAME_WCHARS 14             ; "ffxidb_rs.dll" + NUL, UTF-16 units (checked below)

; =====================================================================
;  rs_ensure -- eax = the Rust API table, or 0 when ffxidb_rs.dll is not
;  available. Loads it on the first call (one attempt per process; a
;  failure is remembered so the stubs fall through to stock behaviour at no
;  cost). Preserves every register but eax; clobbers flags.
; =====================================================================
rs_ensure:
    mov     eax, [g_api]
    test    eax, eax
    jnz     .r
    cmp     byte [g_tried], 0
    jne     .r                          ; already failed: eax = 0
    pushad
    call    rs_load
    popad
    mov     eax, [g_api]
.r:
    ret

; rs_load -- locate ffxidb_rs.dll next to this DLL, LoadLibraryW it, fetch
; its table through the exported ffxidb_rs_api(RS_API_VERSION) (cdecl), and
; hand it our load address through RS_INIT. Any failure leaves g_api = 0.
rs_load:
    mov     byte [g_tried], 1
    push    ws_kernel32
    call    [IAT_GetModuleHandleW]
    test    eax, eax
    jz      .fail
    mov     ebx, eax                    ; kernel32
    push    s_GetModuleFileNameW
    push    ebx
    call    [IAT_GetProcAddress]
    test    eax, eax
    jz      .fail
    mov     [g_fn_gmfn], eax
    push    s_LoadLibraryW
    push    ebx
    call    [IAT_GetProcAddress]
    test    eax, eax
    jz      .fail
    mov     [g_fn_ll], eax
    push    s_FreeLibrary
    push    ebx
    call    [IAT_GetProcAddress]
    test    eax, eax
    jz      .fail
    mov     [g_fn_fl], eax
    ; our own path: STOCK(0) is the relocated image base, i.e. our HMODULE
    push    PATH_WCHARS
    push    g_path
    push    STOCK(0)
    call    [g_fn_gmfn]                 ; -> eax = characters written
    test    eax, eax
    jz      .fail
    cmp     eax, PATH_WCHARS - DLLNAME_WCHARS
    jae     .fail                       ; no room to append the file name
    lea     edi, [g_path + eax*2]       ; just past the last character
.back:
    cmp     edi, g_path
    jbe     .fail                       ; no backslash at all
    sub     edi, 2
    cmp     word [edi], '\'
    jne     .back
    add     edi, 2                      ; keep the backslash
    mov     esi, ws_dllname
    mov     ecx, DLLNAME_WCHARS         ; includes the terminating NUL
.copy:
    mov     ax, [esi]
    mov     [edi], ax
    add     esi, 2
    add     edi, 2
    dec     ecx
    jnz     .copy
    push    g_path
    call    [g_fn_ll]                   ; LoadLibraryW(path)
    test    eax, eax
    jz      .fail
    mov     [g_mod], eax
    push    s_entry
    push    eax
    call    [IAT_GetProcAddress]        ; ffxidb_rs_api
    test    eax, eax
    jz      .fail
    push    RS_API_VERSION
    call    eax                         ; cdecl -> eax = table or 0
    add     esp, 4
    test    eax, eax
    jz      .fail
    mov     [g_api], eax
    push    STOCK(0)
    call    [eax+RS_INIT]               ; init(ffxidb_base)
    ret
.fail:
    mov     dword [g_api], 0
    ret

; =====================================================================
;  cave_apply -- from FfxiDB::ApplySettings (hook at 0x10071969). esi = this,
;  ebp = its frame. Displaced: mov eax,[ebp-0x14]; cmp eax,0xf  (the flags of
;  that cmp feed the stock jump that follows, so they are set last).
;  When the Rust DLL is missing this is where the user is told, once.
; =====================================================================
cave_apply:
    call    rs_ensure
    test    eax, eax
    jz      .noapi
    push    esi
    call    [eax+RS_APPLY]              ; apply_settings(this)
    jmp     .done
.noapi:
    cmp     byte [g_warned], 0
    jne     .done
    mov     byte [g_warned], 1
    mov     ecx, [esi+FLD_CORE]
    mov     ecx, [ecx+8]                ; console service
    push    msg_noapi
    push    ecx
    mov     edx, [ecx]
    call    [edx+0xc]                   ; print(service, text)
.done:
    mov     eax, [ebp-0x14]             ; displaced
    cmp     eax, 0xf                    ; displaced
    ret

; =====================================================================
;  cave_command -- jumped to from the dispatcher's "nothing matched"
;  fallthrough (hook at 0x1006ff44). ebp = dispatcher frame: this at
;  [ebp-0x2c], &tokens vector at [ebp-0x34] (its first dword = data pointer,
;  0x18-byte std::strings), token count at [ebp-0x30]. Handled -> the
;  dispatcher's success exit; else replay the displaced instructions and run
;  the stock unknown-command handler. ebx is live in the dispatcher and is
;  preserved by the stdcall slot.
; =====================================================================
cave_command:
    call    rs_ensure
    test    eax, eax
    jz      .orig
    push    dword [ebp-0x30]            ; count
    mov     ecx, [ebp-0x34]
    push    dword [ecx]                 ; tokens
    push    dword [ebp-0x2c]            ; this
    call    [eax+RS_COMMAND]            ; -> eax = handled
    test    eax, eax
    jnz     R_cmd_done
.orig:
    mov     edi, [ebp-0x34]             ; displaced
    lea     esi, [ebp-0x40]             ; displaced
    jmp     R_cmd_orig

; =====================================================================
;  cave_loadtex -- from the tail of LoadMapForZone (hook at 0x100731dd, the
;  unconditional `mov byte [esi+0x238],1`; runs on every map load). esi =
;  this. The Rust side builds the square sprites and (re)creates the overlay
;  element. edx/edi are live here: everything is saved.
; =====================================================================
cave_loadtex:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    esi
    call    [eax+RS_MAP_LOADED]         ; map_loaded(this)
.d:
    popad
    mov     byte [esi+FLD_LOADED], 1    ; displaced
    ret

; =====================================================================
;  tramp_mask / tramp_frame -- replace the SetTexture `push [esi+field]` at
;  the map-mask bind (0x100705a9) and ring-frame bind (0x1007082b). Entered
;  by `call`, so [esp] is the return address: the texture dword is swapped
;  into its place and the stub jumps back, leaving exactly what the push
;  would have. Only eax is dead at these sites; ecx/edx are saved around the
;  slot call. The next stock instruction is a call, so xmm registers are dead.
; =====================================================================
tramp_mask:
    push    ecx
    push    edx
    call    rs_ensure
    test    eax, eax
    jz      .stock
    push    0                           ; which = mask
    push    esi                         ; this
    call    [eax+RS_TEXTURE]            ; -> eax = texture
    jmp     .emit
.stock:
    mov     eax, [esi+FLD_MASK]
.emit:
    pop     edx
    pop     ecx
    xchg    eax, [esp]                  ; texture where the push belongs, eax = return address
    jmp     eax

tramp_frame:
    push    ecx
    push    edx
    call    rs_ensure
    test    eax, eax
    jz      .stock
    push    1                           ; which = frame
    push    esi
    call    [eax+RS_TEXTURE]
    jmp     .emit
.stock:
    mov     eax, [esi+FLD_FRAME]
.emit:
    pop     edx
    pop     ecx
    xchg    eax, [esp]
    jmp     eax

; =====================================================================
;  cave_dotclip -- jumped to from the entity-dot clip test (hook at
;  0x1006e72c, a straight-line window). On entry xmm0 = radius (single),
;  xmm1 = dy, xmm2 = dx, edi = this; esp unchanged. Stores the radius as the
;  stock code did, then computes the Euclidean distance (round frame) or the
;  Chebyshev distance (square frame) into xmm0 for the stock compare at
;  R_dotclip. Stays in assembly: the xmm registers are live.
; =====================================================================
cave_dotclip:
    cvtps2pd xmm0, xmm0                 ; displaced: radius -> double
    movsd    [esp+0x50], xmm0           ; displaced: store radius
    test     byte [edi+FLD_FLAG], 1
    jnz      .square
    mulss    xmm1, xmm1                 ; dy^2
    mulss    xmm2, xmm2                 ; dx^2
    addss    xmm1, xmm2
    cvtps2pd xmm0, xmm1
    sqrtsd   xmm0, xmm0                 ; |(dx,dy)|
    jmp      R_dotclip
.square:
    andps    xmm1, [abs_mask]           ; |dy|
    andps    xmm2, [abs_mask]           ; |dx|
    maxss    xmm1, xmm2                 ; Chebyshev metric
    cvtss2sd xmm0, xmm1
    jmp      R_dotclip

; =====================================================================
;  co_render -- tail of RenderImpl (hook at 0x10070b57). esi = this.
;  Displaced: mov eax,[esi+0xd8].
; =====================================================================
co_render:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    esi
    call    [eax+RS_RENDER]             ; render(this)
.d:
    popad
    mov     eax, [esi+0xd8]             ; displaced
    ret

; =====================================================================
;  cave_unload -- from FfxiDB::OnUnload (hook at 0x10069876). ecx = the
;  PLUGIN OBJECT (a virtual override), not the minimap state the other
;  hooks pass; the Rust side adds 0x148 (offsets::this::PLUGIN_TO_MINIMAP).
;  Displaced: mov word [ecx+0x380],0; the stock code then expects
;  eax = [ecx+0x378].
;  After the Rust side has torn down, the companion is FreeLibrary'd so a
;  rebuilt ffxidb_rs.dll is picked up by `//load ffxidb` (this DLL is
;  remapped fresh by Windower; without the free the companion's refcount
;  stays at one and LoadLibraryW returns the stale copy). g_api is zeroed
;  and g_tried set first, so any hook that fires during the rest of the
;  teardown falls through to stock code instead of into unmapped memory.
;  Rule for the Rust side: nothing in it may be referenced from outside
;  (threads, installed hooks, callbacks) once unload() returns.
; =====================================================================
cave_unload:
    push    ecx
    push    edx
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    dword [esp+4]               ; this (the saved ecx)
    call    [eax+RS_UNLOAD]             ; unload(this)
    mov     dword [g_api], 0
    mov     byte [g_tried], 1
    mov     eax, [g_mod]
    test    eax, eax
    jz      .d
    mov     dword [g_mod], 0
    push    eax
    call    [g_fn_fl]                   ; FreeLibrary(ffxidb_rs.dll)
.d:
    pop     edx
    pop     ecx
    mov     word [ecx+0x380], 0         ; displaced
    mov     eax, [ecx+0x378]            ; what the stock prologue left in eax
    ret

; =====================================================================
;  co_load_hook -- jumped to from the settings section loader at
;  0x1003ac6b for every child element: edi = the TiXmlElement, esi = the
;  node, ebp = the loader's frame. A consumed <Coords> block skips to the
;  next sibling (dropping the pending comment at [ebp-0x34], which belongs
;  to the flat tree); anything else replays the displaced instructions:
;     mov ecx,[edi+0x18]; test ecx,ecx; jz next_sibling; (continue)
; =====================================================================
co_load_hook:
    call    rs_ensure
    test    eax, eax
    jz      .not
    push    edi
    call    [eax+RS_LOAD_ELEM]          ; load_element(elem) -> consumed
    test    eax, eax
    jz      .not
    mov     dword [ebp-0x34], 0
    jmp     R_load_next
.not:
    mov     ecx, [edi+0x18]             ; displaced: first child
    test    ecx, ecx                    ; displaced
    jz      R_load_next                 ; displaced: no child -> next sibling
    jmp     R_load_cont

; =====================================================================
;  cave_save -- from the full settings rewrite (hook at 0x10023982), right
;  after <global> has been created: eax = its TiXmlElement. Displaced:
;  mov [ebp-0x244],eax.
; =====================================================================
cave_save:
    mov     [ebp-0x244], eax            ; displaced
    pushad
    mov     ebx, eax
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    ebx
    call    [eax+RS_SAVE_GLOBAL]        ; save_global(global)
.d:
    popad
    ret

; =====================================================================
;  cave_mapgate -- replaces RenderImpl's `cmp byte [esi+0x238],0` (hook at
;  0x100700ac), which is followed by the stock `jz epilogue`. The Rust side
;  decides whether the whole minimap draw is skipped this frame (game map
;  open + HideOnMap; it draws the overlay itself in that case). Skip -> ZF
;  set so the stock jz takes the epilogue; else the displaced compare.
;  Flags survive `ret`.
; =====================================================================
cave_mapgate:
    pushad
    mov     byte [g_gate], 0
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    esi
    call    [eax+RS_MAP_GATE]           ; map_gate(this) -> skip
    mov     [g_gate], al
.d:
    popad
    cmp     byte [g_gate], 0
    jne     .skip
    cmp     byte [esi+FLD_LOADED], 0    ; displaced
    ret
.skip:
    cmp     al, al                      ; ZF = 1
    ret

; =====================================================================
;  cave_mouse -- entry of FfxiDB::MouseImpl (hook at 0x10071a30, jmp).
;  thiscall: ecx = this, [esp] = return address, then kind, delta, flag,
;  x, y (ret 0x14). The Rust side consumes the event while the full-screen
;  map is on (drag = pan, wheel = zoom) and answers 1; the stub then
;  returns "handled" (al = 1, as the stock does) without the stock
;  handler. Otherwise the displaced prologue runs and the stock continues.
;  Displaced: push ebx; mov ebx,esp; sub esp,8.
; =====================================================================
cave_mouse:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .stock
    lea     ebx, [esp+32]               ; the frame as MouseImpl saw it: [ebx] = return address
    push    dword [ebx+0x14]            ; y
    push    dword [ebx+0x10]            ; x
    push    dword [ebx+0x0c]            ; flag
    push    dword [ebx+0x08]            ; delta
    push    dword [ebx+0x04]            ; kind
    push    dword [esp+24+20]           ; this (ecx as pushad saved it, 5 pushes above it)
    call    [eax+RS_MOUSE]              ; -> eax: 1 consumed
    test    eax, eax
    jz      .stock
    popad
    mov     eax, 1                      ; handled
    ret     0x14
.stock:
    popad
    push    ebx                         ; displaced
    mov     ebx, esp
    sub     esp, 8
    jmp     R_mouse_cont

; =====================================================================
;  cave_pan -- RenderImpl, right after it stored the player's texture
;  position at [esi+0xa8]/[esi+0xac] (hook at 0x10070166, jmp). esi = this,
;  eax = the device, three SetRenderState arguments already pushed; the
;  xmm registers are dead (the displaced call clobbers them anyway).
;  Displaced: mov eax,[eax]; call [eax+0xc8].
; =====================================================================
cave_pan:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .d
    push    esi
    call    [eax+RS_PAN]                ; pan(this)
.d:
    popad
    mov     eax, [eax]                  ; displaced
    call    [eax+0xc8]                  ; displaced (stdcall: pops its arguments)
    jmp     R_pan_cont

; =====================================================================
;  cave_key -- the plugin's OnKey virtual (FfxiDB vtable slot +0x78,
;  which the stock left at WindowerPlugin::OnKey's `return 0`; the patcher
;  repoints the slot here). thiscall: ecx = the plugin object, args key,
;  flags, blocked (ret 0xc); al != 0 blocks the key from the game. The
;  Rust side closes the full-screen map on its close key.
; =====================================================================
cave_key:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .stock
    lea     ebx, [esp+32]               ; [ebx] = return address
    push    dword [ebx+0x0c]            ; blocked
    push    dword [ebx+0x08]            ; flags
    push    dword [ebx+0x04]            ; key
    push    dword [esp+12+24]           ; this (ecx as pushad saved it, 3 pushes above it)
    call    [eax+RS_KEY]                ; -> eax: 1 block
    test    eax, eax
    jz      .stock
    popad
    mov     eax, 1
    ret     0x0c
.stock:
    popad
    xor     eax, eax                    ; the default: not handled
    ret     0x0c

; =====================================================================
;  cave_hover -- the dot + label drawer (0x1006e6e0) at the start of its
;  hover branch (hook at 0x1006eaff, jmp): the pointer is within the dot's
;  radius and the stock is about to show the entity's name in its own
;  label element. edi = this, ebx = the dot's colour, [esp+0x48] = the
;  entity's name (a std::string, the drawer's third argument, copied there
;  by the prologue). The Rust side takes the name for the full map's
;  pointer label and answers 1 to skip the stock label (placed in raw
;  pixels, it drifts at any uiscale but 1); 0 runs the stock branch.
;  Displaced: mov eax,[edi+0x94].
; =====================================================================
cave_hover:
    pushad
    call    rs_ensure
    test    eax, eax
    jz      .stock
    push    dword [esp+32+0x48]         ; the name (std::string)
    push    dword [esp+4]               ; this (edi as pushad saved it, one push above it)
    call    [eax+RS_HOVER]              ; -> eax: 1 the patch labels it
    test    eax, eax
    jz      .stock
    popad
    jmp     R_hover_skip
.stock:
    popad
    mov     eax, [edi+0x94]             ; displaced
    jmp     R_hover_cont

; =====================================================================
;  cave_radius -- the dot drawer's hover radius (hook at 0x1006eaed, jmp):
;  the stock takes the pointer to be on a dot within (sprite size + 4) / 2
;  units of it, scaled by the pixels per unit into xmm1 here; that is the
;  dot's own radius plus two units, too exact a target. The radius is
;  grown by hover_grow before the compare (on the minimap and the full
;  map alike). Displaced: mulss xmm1,[edi+8].
; =====================================================================
cave_radius:
    mulss   xmm1, [edi+8]               ; displaced: times the pixels per unit
    mulss   xmm1, [hover_grow]
    jmp     R_radius_cont

; =====================================================================
;  data
; =====================================================================
align 16
abs_mask:     dd 0x7fffffff, 0x7fffffff, 0x7fffffff, 0x7fffffff

hover_grow:   dd 2.0                    ; the dot hover radius, times the stock's
g_api:        dd 0                      ; the Rust API table, 0 until loaded
g_mod:        dd 0                      ; ffxidb_rs.dll module handle
g_fn_gmfn:    dd 0                      ; kernel32!GetModuleFileNameW
g_fn_ll:      dd 0                      ; kernel32!LoadLibraryW
g_fn_fl:      dd 0                      ; kernel32!FreeLibrary
g_gate:       db 0                      ; this frame's map_gate result
g_tried:      db 0                      ; rs_load ran (success or not)
g_warned:     db 0                      ; the missing-DLL message was printed
align 4
g_path:       times PATH_WCHARS dw 0    ; our directory + the Rust DLL's name
ws_dllname:   dw __utf16__("ffxidb_rs.dll"), 0
%if ($ - ws_dllname) / 2 != DLLNAME_WCHARS
%error "DLLNAME_WCHARS does not match ws_dllname"
%endif
ws_kernel32:  dw __utf16__("kernel32.dll"), 0
s_GetModuleFileNameW: db "GetModuleFileNameW", 0
s_LoadLibraryW:       db "LoadLibraryW", 0
s_FreeLibrary:        db "FreeLibrary", 0
s_entry:      db "ffxidb_rs_api", 0
msg_noapi:    db "FFXIDB: ffxidb_rs.dll not found next to FFXIDB.dll (or wrong version); square mode and coords are off.", 0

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
    db "    \cs(255,255,255)co|coords mapcal [<L-N>|reset]\cr - Calibrates the full-screen map for pointer coordinates (two samples).", 10
    db "    \cs(255,255,255)tr|track [on|off|<setting> [<value>]]\cr - Shows or sets the wide-scan tracking marker on the minimap: enabled, color, size.", 10
    db "    \cs(255,255,255)ic|icons [on|off|<setting> [<value>]]\cr - Shows or sets the game's map points of interest (home points, guides, waypoints, maws, exits) on the minimap: enabled, size, showlocked, showexits, style (game|glyph), opacity.", 10
    db "    \cs(255,255,255)fs|full [on|off|zoom <percent>|opacity <percent|minimap>|closekey <code>|cancelbutton <index>|zoom+|zoom-|center|player|keys|pad]\cr - Toggles the full-screen map (the minimap grown to the screen): drag to pan, wheel to zoom, Escape or the cancel button closes it (keys/pad print the codes to bind).", 10
    db "    \cs(255,255,255)stock\cr - Prints where the patch found the stock routines it hooks into in this plugin build.", 10
    db "    \cs(255,255,255)ver|version\cr - Prints which build of ffxidb_rs.dll is running (time and git revision)."
    times ((3 - (($ - co_help) % 4)) + 4) % 4 db ' '
co_help_end:
    db 0
