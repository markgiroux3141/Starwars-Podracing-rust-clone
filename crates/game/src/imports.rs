//! The recompiled functions that ports call, by their N64Recomp C symbols.
//!
//! A port calls a callee as `recomp::call(imports::func_X, &mut mem, ctx)`.
//! Whatever links `game` defines these: the oracle in the tests (the
//! recompiled C if it is compiled in, else a stub that runs a test double or
//! traps), and later the game build (the recompiled C, or a Rust port
//! exported under the same name).

use crate::recomp::recomp_imports;

recomp_imports! {
    func_800005B4, // point in triangle
    func_8000097C, // collision record step
    func_80000B00, // nearest point of a triangle's edges
    func_80000D80, // line meets plane
    func_80000E94, // point against a triangle clipped to the slab
    func_80001864, // the nearest point of a triangle kept
    func_80001D34, // ray_plane
    func_80001E80, // ray against triangle
    func_80002BD4, // four points beyond a box
    func_80002E2C, // three points beyond a box
    func_8000550C, // matrix stack reset
    func_800059A8, // matrix stack top
    func_80005B1C, // a setting by its number
    func_80005B80, // object table clear
    func_80005BB8, // object start
    func_80005CAC, // key fraction
    func_80005CD4, // float track value
    func_80005DA8, // vec3 track value
    func_80005F54, // rotation track value (slerp)
    func_80006704, // key segment
    func_80006D5C, // animation object by id and kind
    func_80006DE8, // object range
    func_80006E50, // object flags |=
    func_80006E60, // object flags &= !
    func_80006E74, // track time
    func_80006EB4, // [o + 0x110] = x
    func_80006EC0, // track time blend
    func_80006F28, // object +0xDC
    func_80006FD4, // empty
    func_8000787C, // volume word from a float
    func_80007A44, // slot +0x18 clear
    func_80007CE4, // handle lookup
    func_80007D44,
    func_80007F5C, // handle length
    func_80008718, // special sound id
    func_80008750, // store byte 0x8009A324
    func_80008760, // sound request
    func_80008B14, // sound request if audible
    func_80008B68, // sound request at least 1.0
    func_80008BC4, // a sound at a point with its own range
    func_80008C58, // sound at a point
    func_80008F58,
    func_80008F6C,
    func_80009134,
    func_800091B0,
    func_80009278,
    func_800092B0,
    func_800092EC,
    func_800093B0,
    func_80009524,
    func_8000953C,
    func_8000955C,
    func_80009704,
    func_80009744, // mode parameters
    func_80009C0C, // the sounds along a track
    func_80009FA0, // draw a sprite record
    func_8000A330, // the listed sprites of a class drawn
    func_8000A44C, // record init
    func_8000A4D8,
    func_8000A920, // record or global on/off
    func_8000AA04, // record +0/+2 halfwords
    func_8000AA78, // record +4/+6 halfwords
    func_8000AAC0, // record +8/+0xC floats
    func_8000AAF8, // record +0x10 float
    func_8000AB24, // record or global colour bytes
    func_8000ABD4, // record texture pixels
    func_8000AC34, // record flags |=
    func_8000AC60, // record flags &= !
    func_8000ACC0, // entries reset
    func_8000AED4, // entry flags |=
    func_8000AEFC, // entry +6/+4/+8
    func_8000AF4C, // entry floats
    func_8000B02C, // entry +0xC/+0x10
    func_8000B1B0, // entry select
    func_8000B254, // a node's transform as a matrix
    func_8000B318,
    func_8000B98C, // nearer selected entry's matrix
    func_8000BB78,
    func_8000C5F0, // push current id
    func_8000C6C8, // float clamp-add
    func_8000C724, // int clamp-add
    func_8000CC1C, // edit tuning value
    func_8000D5EC, // edit setting
    func_8000D7DC, // push id 1
    func_8000D818, // pause or sound mode switch (guess)
    func_8000DA6C, // [0x8009B7E4]
    func_8000E680, // record position from pixels
    func_8000E738, // record +4/+6 from pixels
    func_8000E8C4, // node tree first word (self)
    func_8000E9BC, // six optional bytes
    func_8000EA4C, // node tree bytes (self)
    func_8000EBE8, // project a point
    func_8000EEE0, // HUD record scaled and faded
    func_8000F0DC, // HUD marker fading by counter and centre distance, eight satellites
    func_8000F5A0, // depth probes
    func_8000FCA4,
    func_8000FCBC,
    func_8000FD74, // 2x8 table entry
    func_8000FE1C, // what is drawn reset
    func_8000FE78, // what is drawn reset
    func_8000FEAC, // marker word and triple
    func_8000FEF0, // what is drawn reset
    func_8000FF54, // light triple k
    func_80010014,
    func_80010040, // what is drawn reset
    func_8001004C, // decode a handle
    func_800116E8, // listed records off
    func_80011764,
    func_80011778,
    func_800117A4,
    func_800117E4,
    func_800117F0,
    func_80011814,
    func_80011824,
    func_80011838, // what is drawn reset
    func_80011928,
    func_80011940, // comp_decompress
    func_80011CDC, // rom_read
    func_80011D60, // rom_read_small
    func_80011E54, // select pointer k
    func_80011EA4, // select font k
    func_80011ECC, // text position
    func_80011EE8, // text position, read
    func_80011F04, // colour
    func_80011F38, // glyph rectangle
    func_800125E4, // texture load
    func_800129E4, // text width
    func_80012BF0, // text drawer
    func_80013DC0, // draw a string
    func_800141EC, // set up a glyph
    func_80014568, // a glyph with outline copies
    func_80014C98, // pipe sync
    func_80014CC0, // sin and cos in degrees
    func_80014D20, // tangent in degrees
    func_80014D4C, // asin in degrees
    func_80014F2C, // acos in degrees
    func_80014F54, // atan2 in degrees
    func_80015190, // vec2 multiply-add
    func_800151C0, // vec2 length
    func_800151E0, // a plane vector normalised
    func_80015268, // vec3 set
    func_80015288, // vec3 copy
    func_800152CC, // vec3 equal
    func_80015328, // vec3 add
    func_8001535C, // vec3 subtract
    func_80015390, // vec3 dot
    func_800153C0, // vec3 length
    func_800153EC, // vec3 squared distance
    func_80015470, // vec3 distance
    func_800154D0, // vec3 normalise
    func_80015538, // vec3 cross
    func_800155C0, // vec3 scale
    func_800155EC, // vec3 multiply-add
    func_80015630, // vec3 linear combination
    func_80015694, // matrix row set
    func_800156B8, // matrix row get
    func_800156DC, // 4x4 copy
    func_80015724, // 4x4 product
    func_80015C30, // 4x4 product in place
    func_800160BC, // matrix inverse
    func_80016260, // ludcmp (n = 3)
    func_800167E4, // lubksb (n = 3)
    func_80016A20, // 4x4 inverse
    func_80016BF4, // vec3 x 3x3
    func_80016CAC, // point x 4x4
    func_80016D78, // vec4 set
    func_80016DD8, // vec4 x 4x4
    func_80016F0C, // 4x4 to translation and angles
    func_8001723C, // rotation from three angles (4x4)
    func_8001734C, // rotation from three angles (3x3)
    func_8001745C, // 4x4 rotation from three angles
    func_800174B8, // 4x4 from position and angles
    func_80017520, // 4x4 scale
    func_80017580, // 4x4 translation
    func_800175E0, // rotation about an axis
    func_80017824, // matrix rotated about an axis
    func_80017874, // 4x4 identity
    func_800178C4, // b times rotation about an axis
    func_80017918, // 4x4 rows scaled
    func_800179EC, // triangle plane
    func_80017AC0, // plane from normal and point
    func_80017B34, // node rotation from angles
    func_80017B7C, // node translation set
    func_80017BA8, // 4x4 to node transform
    func_80017C18, // node transform to 4x4
    func_80017C98, // node transform to 4x4 (same code)
    func_80017D18, // a node's transform from six floats
    func_80017D48, // a node's form
    func_80017D58, // node float k
    func_80017DA4, // node type word
    func_80017DAC, // [o + 0x14]
    func_80017DB4, // child k
    func_80017E20, // node six floats
    func_80017E54, // [o+0x14]
    func_80017E5C, // [o+0x18][k]
    func_80017E70, // node +8 setter
    func_80017EE4, // [o + 4]
    func_80017EEC, // [o + 4] = v
    func_80017EF4, // [o]
    func_80017F20, // returns 4
    func_80017F28, // RECORDS_170 + 0x170 k
    func_80017F64,
    func_80017FD0, // a node's world matrix
    func_80018114, // [o + 0x168] = v
    func_8001811C, // field by selector
    func_800181BC, // node flags walk (self)
    func_800182FC, // [o+8] / [o+4] by selector
    func_80018324, // node header init
    func_800183A8, // [o + 4] (second)
    func_80018450, // empty (two arguments)
    func_80018470,
    func_80018480,
    func_8001F464, // bit 1 of [0x80113688]
    func_80028D60, // a camera turned to its target
    func_80029494, // the boxes of an object's models
    func_80029A3C, // profile record reset
    func_80029C24, // part prices and affordability
    func_8002AFFC, // the menu's camera pointed at a place
    func_8002B3C8, // the menu's camera aimed at a target
    func_8002D4C4, // menu sound by id
    func_8002D968, // three bytes equal (bit 14)
    func_8002D9D0, // 4 or 3
    func_8002DAD0, // unlock bit
    func_8002EA28, // pads update
    func_8002F054, // [0x800A26F4]
    func_8002F060, // f0 = [0x800D7740]
    func_8002F144, // pause sound
    func_8002F1CC,
    func_8002FAC4, // heap_set_cursor
    func_8002FAFC, // heap_cursor
    func_8002FC58, // heap_free
    func_8002FC80, // heap_check
    func_8002FDF8,
    func_8002FEE4,
    func_8002FF38, // sprite_load
    func_80030154,
    func_80030174,
    func_80030274,
    func_80030298,
    func_80030328, // texture_read
    func_800304AC, // texture_get
    func_800305E8,
    func_80030964, // start a block's animations
    func_80030A7C,
    func_80030B90,
    func_80030C08,
    func_80030C98,
    func_800314DC, // channel set
    func_80031560, // channel start (self-call for all four)
    func_800315D8, // channel +0xC = 0 (self-call)
    func_80031640, // channel +8 = 0 (self-call)
    func_80031924, // stop channel
    func_800319F4, // start channel entry
    func_80031AB0,
    func_80031BBC, // stop channel
    func_800320E0, // stats normalised
    func_800321F0, // stat update
    func_80032F2C, // stats from parts
    func_800334F4, // ease toward a clamped ratio
    func_80033590, // a point on a node pair
    func_80033780, // a part turned and scaled in place
    func_80033878, // place a node pair
    func_80033B94, // object +0x114 or 0
    func_80033DD0, // ring of 256 x 32 bytes
    func_80033E08, // Mtx ring next
    func_80033E40, // keep the view (guess)
    func_80034374, // 3x4 stack top as 4x4
    func_800344F4, // 4x4 float to Mtx
    func_80034650, // 4x3 float to Mtx
    func_80034948, // matrices to the RSP
    func_800349C4, // model-view matrix
    func_80034DA8, // DL projection + force matrix, clear flag
    func_80034E20, // model matrix and forced product
    func_8003527C, // DL projection + force matrix from cam
    func_800352E4, // DL projection + force matrix
    func_800358A0, // settings-adjusted geometry mode
    func_8003594C, // material render flags
    func_80035BF0, // render state commands
    func_8003609C, // render mode switches
    func_80036314, // material texture commands
    func_800366DC, // reflection LookAt
    func_80036A1C, // box culling against the clip matrix at 0x80112E60
    func_80036F98, // a model's parts into a display list
    func_80038C3C, // render state reset
    func_80038D5C, // append the projection matrix
    func_80038DBC, // settings bit 6
    func_80038DF8, // six halfwords
    func_80038E58, // default Lights1
    func_80038ED0, // light slot
    func_80038F68, // light slot from default
    func_80038FE8, // light slot second light
    func_800390C0, // crc32_table_init
    func_80039178, // crc32
    func_80039CD8, // save or restore three words
    func_8003A4A0, // a spline point's position
    func_8003A568, // spline walker point
    func_8003A5D0, // evaluate a spline segment
    func_8003ABA0, // spline walker step
    func_8003AE64, // advance a spline walker
    func_8003B02C, // a spline walker's frame as a matrix
    func_8003B184, // the frame a little further along the spline
    func_8003B250, // start a spline walker
    func_8003B300, // four screen words
    func_8003B324, // rotated screen quad
    func_8003B860, // screen quad with a moved corner
    func_8003BAB0, // textured screen rectangle
    func_8003D110, // render state reset
    func_8003D370, // DL render state
    func_8003D444, // the render state reset
    func_8003D488, // [0x800A48D4] = v & 0xFFFF
    func_8003D49C, // a screen position as fractions
    func_8003D4F4, // draw a sprite
    func_8003E0A0, // texture scroll
    func_8003E1D0, // three words cleared
    func_8003E2B0, // message line (guess)
    func_8003E59C, // draw the listed marks
    func_8003E870, // draw the first queued string list
    func_8003E920, // draw the second queued string list
    func_8003F300, // pool elements init
    func_8003F714, // pool element by tag
    func_8003F7B8, // pool count by id
    func_8003F800, // pool iteration begin
    func_8003F8FC, // debug hook message
    func_8003F99C, // element callback
    func_8003FA24, // pool broadcast
    func_8003FB78, // pool count and base
    func_8003FBD4, // allocate an element
    func_8003FC94, // free a pool's elements
    func_8003FD7C, // free an element
    func_8003FDCC, // nearest pool elements
    func_80040050, // a timer with a warning sound
    func_800401FC, // a light blended toward its target slot
    func_800408D0, // a light slot from a record
    func_80040CE8, // view settings from the pod's surface (guess)
    func_8004110C, // save a pose
    func_80041214, // save a pose by [o+0x80]
    func_80041258, // a view's swing round its pod
    func_800419B4,
    func_800419EC,
    func_80041D14,
    func_80041F40,
    func_80042970,
    func_80042BB8,
    func_80042EEC,
    func_800454A8,
    func_80045588,
    func_80045634,
    func_80045694,
    func_80045C88,
    func_80045DA0,
    func_80045E80,
    func_80045F60,
    func_80046670,
    func_80048F74, // a group's objects ordered for drawing
    func_8004E034, // cosine ease
    func_8004E488, // mask bits set/clear
    func_8004FE30, // choose slot
    func_8005058C, // camera transition start
    func_80051934, // random sign
    func_80051994, // swap two player table words
    func_800519C0, // racer stats with a part changed
    func_80051FF4, // first zero of four words
    func_800520C8, // the player with a record
    func_80052134, // progress figure
    func_800521C0, // progress figure
    func_80052A08,
    func_80053220, // menu buttons pressed
    func_8005D10C,
    func_8005D310,
    func_8005D324,
    func_8005EEFC, // root
    func_80060C6C, // show or hide a node by flag bit 2
    func_80062EC8,
    func_80064A48, // a child node's position
    func_80064A88, // the row's way there stepped
    func_80064E90, // hide and free
    func_80065804,
    func_80065810, // start a Smok element
    func_80065C50, // set position
    func_80065C74, // set vector
    func_80065C98, // set +0x68
    func_80065CB0, // set +0xF0
    func_80065CD0, // two angles
    func_80065E54, // pitch and roll toward the ground (guess)
    func_80067718, // engine flame (guess)
    func_8006C6D0,
    func_8006D0C0, // whether a way is too far
    func_8006D150,
    func_8006D9DC,
    func_8006DB1C, // engine pitch with a gear (guess)
    func_80071820, // charge a meter
    func_80073470,
    func_800735BC, // run object list
    func_80073640, // stop object list
    func_800736AC, // any object of a list stopped or finished
    func_80073714,
    func_80073834,
    func_800738D4, // a part stretched between two points
    func_80073C58, // float clamp
    func_80073CD0,
    func_80074474,
    func_800745AC, // a pod's air brakes and flaps
    func_800747E4, // a pod's part and engine spinning
    func_80074B08,
    func_80074CDC,
    func_8007531C, // material collect (self)
    func_80075490, // material hand-out (self)
    func_800755FC, // share materials
    func_80075648, // a flash at a pod part
    func_80075940,
    func_80075A3C, // a point pushed out of a slab between two planes
    func_80075BA8,
    func_80075FC4, // a beam between two pods' points
    func_80076180, // the fire of a pod's engines
    func_80076B34,
    func_80077054,
    func_80077C94, // a pod's puff of dust
    func_800784F8,
    func_80079714, // a value that follows a target
    func_80079824,
    func_8007B34C, // start a Toss element
    func_8007B41C,
    func_8007B430, // first textured material (self)
    func_8007B544, // set a tree's animations (self)
    func_8007B6CC, // object list: bit 28 set, restarted
    func_8007B744, // object list: bit 28 cleared, restarted
    func_8007B7BC, // any object of list i stopped or at its end
    func_8007B828, // end an element by its kind
    func_8007B9E4, // the active trigger of a kind ended
    func_8007BA9C, // a place's record
    func_8007BB28, // transform node
    func_8007BBEC, // list i started at a box's centre, or a shake
    func_8007BDF4, // camera shake past a force
    func_8007C4C8, // Trig element of an object
    func_8007D310, // transform node listed
    func_8007D3CC, // set up the track's triggers by kind (guess)
    func_8007DA20,
    func_8007DBA4, // grid cell mask of a box
    func_8007DED8, // set up a node tree's triggers and grid masks (guess)
    func_8007E0AC,
    func_8007E0EC,
    func_8007EE40, // getter [0x800A6700]
    func_8007EE4C, // a walker made on a spline
    func_8007EE98, // a walker set to a segment
    func_8007F22C, // a cleared output
    func_8007F23C, // a cleared output
    func_8007F24C, // a walker moved to a point
    func_8007F914,
    func_80080350, // zero
    func_8008035C, // spline walker value
    func_80080408, // the track's part at a walker
    func_80080498, // a pod's walker moved to the pod
    func_800807E0,
    func_800808E0,
    func_80080A1C,
    func_80080D08, // the kept frame of the spline's end
    func_800811DC, // 64-bit tick count
    func_80081530, // n bytes equal
    func_80081700, // 1 - r / (r + a)
    func_80081730, // point x 4x4 (w = 1)
    func_80081814, // 4x4 split
    func_80081948, // 4x4 compose
    func_800819A4, // projection onto a plane
    func_80081A2C, // closest point on a segment
    func_80081BE8, // side test of three cross products
    func_80081FB0, // closest point on a triangle
    func_80082440, // look-at matrix
    func_80082624, // a pose at one point turned to another
    func_800827C0, // model_load's error path (not yet understood)
    func_800827E0, // quaternion slerp (self)
    func_800829F4, // quaternion to axis and angle
    func_80082B38, // quaternion from axis and angle
    func_80082BE0, // random number
    func_80082C80, // node world matrix (self)
    func_80082FA4, // path to a node (self)
    func_80083134, // path to a node
    func_80083190, // path matrix
    func_800833B4, // set a tree's weights (self)
    func_800834F0, // tube geometry under a node tree (self-recursive)
    func_80083D80, // first box in world space (self)
    func_80083EFC, // the nearest point of a triangle
    func_80084148,
    func_80084324,
    func_800844C8,
    func_800845A0,
    func_80085F78, // camera record +0x154
    func_80085FB0, // perspective matrix (guess)
    func_80086178, // viewport from a rectangle
    func_800862D8, // camera rectangle, viewport, perspective (guess)
    func_8008635C, // camera mode (guess)
    func_800863C8, // a camera's defaults
    func_80086730, // set a camera record's parameters
    func_8008681C, // rigid inverse
    func_80086930, // a camera's matrices
    func_80086A20, // light from floats
    func_80086B8C, // a light's second light from floats
    func_80086CC8, // three halfwords at 0x801488B8
    func_80086EB4, // a camera's commands
    func_80087754,
    func_80087814, // queue a screen rectangle
    func_80087E80, // osRecvMesg (difftest::mq double)
    func_80087FC0, // alHeapDBAlloc
    func_80088020, // alUnlink
    func_80088050, // alLink
    func_800880E0, // osCreateMesgQueue
    func_800883E0, // osAiGetLength (a double)
    func_80089290, // bank patching
    func_80089384,
    func_800894D0, // sound player record allocate
    func_8008A360, // osViSwapBuffer
    func_8008A750, // cosf
    func_8008A8C0, // sinf
    func_8008AB48, // __ull_div
    func_8008AB84, // __ll_lshift
    func_8008ABEC, // __ll_div
    func_8008AC48, // __ll_mul
    func_8008AE30, // osSetEventMesg
    func_8008C550, // osGetCount (no C: a double in tests)
    func_8008C7B0, // osJamMesg (difftest::mq double)
    func_8008C930, // osSendMesg (difftest::mq double)
    func_8008CA80, // __osDisableInt
    func_8008CAA0, // __osRestoreInt
    func_80090500, // osSetIntMask (a double)
    func_80095AA0, // alFilterNew
    func_80096710, // alCopy
}

/// Hooks into the runtime that N64Recomp's generated code calls (recomp.h),
/// for ports that must do the same. Like the functions above, whoever links
/// `game` defines them: the oracle's stub runtime in the tests (every hook
/// traps), the runtime in the game build.
pub mod runtime {
    #[cfg(not(test))]
    extern "C" {
        /// What N64Recomp emits for a branch to itself (`b .`), the idle loop
        /// of a thread with nothing left to do. It doesn't return.
        pub fn pause_self(rdram: *mut u8);

        /// What N64Recomp emits as a jump table's `default:`, an index that
        /// matched no case: the function's name, the `jr` and the table's
        /// address. The generated C carries on after the switch if it returns.
        pub fn switch_error(func: *const core::ffi::c_char, vram: u32, jtbl: u32);

        /// What N64Recomp emits for `break` (in the game, IDO's checks after
        /// `div`: a zero divisor, `INT_MIN / -1`), with the instruction's
        /// address. The generated C carries on after it if it returns.
        pub fn do_break(vram: u32);

        /// N64Recomp's `LOOKUP_FUNC`: the function starting at `vram` (the
        /// register's low word), for an indirect call (`jalr`). Ports call
        /// what it returns with [`crate::recomp::call`], as the generated C
        /// does. In the oracle it resolves like a direct call (the
        /// compiled-in C, or a stub running a double) and traps for an
        /// address where no function starts.
        pub fn get_function(vram: i32) -> Option<crate::recomp::RecompFn>;

        /// N64Recomp's `mfc0 rd, Status`: CP0 Status, sign-extended. The
        /// oracle keeps it in the context's `status_reg` (NOTES.md, "CP0
        /// Status").
        pub fn cop0_status_read(ctx: *mut crate::recomp::RecompContext) -> u64;

        /// N64Recomp's `mtc0 v, Status`: the low word becomes CP0 Status (in
        /// the oracle, `status_reg`; a change of the FR bit traps there).
        pub fn cop0_status_write(ctx: *mut crate::recomp::RecompContext, value: u64);
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn pause_self(_rdram: *mut u8) {
        eprintln!("pause_self is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn switch_error(_func: *const core::ffi::c_char, _vram: u32, _jtbl: u32) {
        eprintln!("switch_error is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn get_function(_vram: i32) -> Option<crate::recomp::RecompFn> {
        eprintln!("get_function is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn do_break(_vram: u32) {
        eprintln!("do_break is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn cop0_status_read(_ctx: *mut crate::recomp::RecompContext) -> u64 {
        eprintln!("cop0_status_read is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn cop0_status_write(_ctx: *mut crate::recomp::RecompContext, _value: u64) {
        eprintln!("cop0_status_write is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }
}
