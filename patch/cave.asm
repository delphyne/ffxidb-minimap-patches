; =====================================================================
; cave.asm -- square-minimap code cave for FFXIDB.dll 1.2.3.14
;
; Assembled by patch_ffxidb.py with NASM (-f bin) at the load address of a
; new RWX section appended to the DLL. The patcher passes the section's VA and
; all engine addresses on the command line via -D, and reads the symbol map so
; it can wire the in-place hooks to the labels below.
;
; Calling conventions of the engine helpers (recovered in decompiled/):
;   FUN_settings_node (0x10014600) __thiscall(ecx=this, &std::string key) -> node* (ret 4)
;   FUN_get_bool      (0x100262d0) __thiscall(ecx=node) -> al               (ret 0)
;   FUN_set_bool      (0x10026170) __thiscall(ecx=node, &bool value)        (ret 4)
;   FUN_str_eq        (0x10008ac0) ecx=data, edx=len, cdecl(ptr, len) -> al (caller cleans 8)
;   FUN_sprite_create (0x100675a0) cdecl(out*, device, factory, decoder)    (caller cleans 0x10)
;   FUN_sprite_store  (0x100677e0) __thiscall(ecx=dest_sprite, &tmp_sprite)  (ret 4)
;
; `this` object fields:  +0x210 texture factory {[0]=factory,[8]=device,vtbl+0x38/+0x40}
;                        +0xdc  circular mask sprite   +0x108 ring frame sprite
;                        +0x239 "map ready" byte       +0x383 square flag (added here)
;
; The DLL has no DYNAMIC_BASE (ASLR off) and is injected at its preferred base
; 0x10000000, so absolute references to this section are safe without new .reloc
; entries. The patcher verifies the base assumption.
; =====================================================================

bits 32
org CAVE_VA

; ---- engine entry points (passed via -D) ----
%define FUN_settings_node 0x10014600
%define FUN_get_bool      0x100262d0
%define FUN_set_bool      0x10026170
%define FUN_str_eq        0x10008ac0
%define FUN_sprite_create 0x100675a0
%define FUN_sprite_store  0x100677e0

; ---- object field offsets ----
%define FLD_FACT   0x210
%define FLD_MASK   0x0dc
%define FLD_FRAME  0x108
%define FLD_READY  0x239
%define FLD_FLAG   0x383

; ---- return addresses (continue original code) ----
%define R_dotclip   0x1006f268      ; after the distance/radius compare setup
%define R_cmd_orig  0x10070a5a      ; original "unknown subcommand" handler body
%define R_cmd_done  0x10070b64      ; dispatcher success epilogue (sets al=1, returns)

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
    mov     ecx, esi                  ; this
    call    FUN_settings_node         ; -> eax = node (callee pops &key)
    mov     ecx, eax
    call    FUN_get_bool              ; -> al
    mov     [esi+FLD_FLAG], al
    add     esp, 0x1c
    ; --- read the Coords enable bool into g_co_on ---
    sub     esp, 0x1c
    mov     eax, [co_key]             ; "Coor"
    mov     [esp], eax
    mov     eax, [co_key+4]           ; "ds\0\0"
    mov     [esp+4], eax
    xor     eax, eax
    mov     [esp+8], eax
    mov     [esp+0xc], eax
    mov     dword [esp+0x10], 6
    mov     dword [esp+0x14], 0xf
    lea     eax, [esp]
    push    eax
    mov     ecx, esi
    call    FUN_settings_node
    mov     ecx, eax
    call    FUN_get_bool
    mov     [g_co_on], al
    add     esp, 0x1c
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
    jnz     .toggle_co
    mov     edi, [ebp-0x34]
    mov     edi, [edi]
    call    tok_ptr
    mov     ecx, eax
    push    2
    push    str_co
    call    FUN_str_eq
    add     esp, 8
    test    al, al
    jnz     .toggle_co
    ; not ours: reproduce the two displaced instructions, resume original
    mov     edi, [ebp-0x34]
    lea     esi, [ebp-0x40]
    jmp     R_cmd_orig
.toggle_co:
    mov     esi, [ebp-0x2c]           ; this
    xor     byte [g_co_on], 1
    sub     esp, 0x1c
    mov     eax, [co_key]
    mov     [esp], eax
    mov     eax, [co_key+4]
    mov     [esp+4], eax
    xor     eax, eax
    mov     [esp+8], eax
    mov     [esp+0xc], eax
    mov     dword [esp+0x10], 6
    mov     dword [esp+0x14], 0xf
    lea     eax, [esp]
    push    eax
    mov     ecx, esi
    call    FUN_settings_node
    mov     ecx, eax
    mov     eax, g_co_on              ; &flag (new value byte)
    push    eax
    call    FUN_set_bool
    add     esp, 0x1c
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
    mov     ecx, esi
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
;  0x10073d20).  Builds the square frame and mask sprites from the PNG
;  bytes embedded below, then runs the displaced instruction.  esi = this.
; =====================================================================
cave_loadtex:
    pushad
    mov     byte [esi+FLD_FLAG], 0    ; default round until ApplySettings runs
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
    mov     byte [esi+FLD_READY], 1   ; displaced instruction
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
;     vtbl 0x34 SetPosition(el, &x, &y)
;  The text manager is reached via *(this+0x230); the device is this+0xd8.
;
;  CALIBRATION: CO_CELL (grid cell size) and the displayed numbers are
;  first guesses from the plugin's own player map coords (this+0xa8/0xac);
;  tune CO_CELL and the coord source against the in-game F7 map.
; =====================================================================
%define EL_CONSOLAS 0x100c5b60          ; &"Consolas" font object (engine static)
%define CO_CELL     50                   ; grid cell size -- CALIBRATE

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
    push    EL_CONSOLAS
    push    2
    push    eax
    mov     edx, [eax]
    call    [edx+0x08]                   ; SetFont
    mov     eax, [g_co_label]
    push    dword [g_co_size]
    push    eax
    mov     edx, [eax]
    call    [edx+0x10]                   ; SetSize
    mov     eax, [g_co_label]
    push    400
    push    eax
    mov     edx, [eax]
    call    [edx+0x14]                   ; SetWeight (normal)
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

; co_position -- fill g_co_px/g_co_py (floats): centered below the frame. esi=this
co_position:
    movss   xmm0, [esi+0x24]             ; map diameter (units)
    mulss   xmm0, [esi+8]                ; * pixels-per-unit
    mulss   xmm0, [co_half]              ; radius = *0.5
    mulss   xmm0, [co_framek]            ; frame reaches a bit past the map
    addss   xmm0, [co_margin]
    addss   xmm0, [esi+0x20]             ; + center Y
    movss   [g_co_py], xmm0
    mov     edi, g_co_buf                ; strlen
    xor     ecx, ecx
.sl:
    cmp     byte [edi+ecx], 0
    je      .sldone
    inc     ecx
    jmp     .sl
.sldone:
    cvtsi2ss xmm1, ecx
    mulss   xmm1, [co_charw]
    mulss   xmm1, [co_half]              ; half the text width
    movss   xmm2, [esi+0x1c]             ; center X
    subss   xmm2, xmm1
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
    cvttss2si eax, [esi+0xa8]            ; player map X -> int   (CALIBRATE)
    mov     [g_co_x], eax
    cvttss2si eax, [esi+0xac]            ; player map Y -> int
    mov     [g_co_y], eax
    mov     eax, [g_co_x]                ; grid column -> letter
    mov     ebx, CO_CELL
    cdq
    idiv    ebx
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
    mov     ebx, CO_CELL
    cdq
    idiv    ebx
    inc     eax
    mov     [g_co_gn], eax
    call    co_build
    call    co_position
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
    mov     eax, [g_co_label]            ; SetPosition(&x, &y)
    push    g_co_py
    push    g_co_px
    push    eax
    mov     edx, [eax]
    call    [edx+0x34]
    mov     eax, [g_co_label]            ; SetColor(white)
    push    0xff
    push    0xff
    push    0xff
    push    0xff
    push    eax
    mov     edx, [eax]
    call    [edx+0x18]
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
co_charw:     dd 0x40a00000              ; 5.0 px per char (8pt monospace estimate)
g_co_size:    dd 0x41000000              ; 8.0 font size
g_co_on:      db 0                        ; Coords enabled
g_co_gl:      db 0                        ; grid letter
g_co_label:   dd 0                        ; text element
g_co_x:       dd 0
g_co_y:       dd 0
g_co_gn:      dd 0                        ; grid number
g_co_px:      dd 0
g_co_py:      dd 0
g_co_buf:     times 48 db 0
co_name:      db "__FFXIDB_COORDS__", 0
co_key:       db "Coords", 0, 0
str_coords:   db "coords", 0
str_co:       db "co", 0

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
