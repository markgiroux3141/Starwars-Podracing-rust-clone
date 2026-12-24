//! The recompiled functions that ports call, by their N64Recomp C symbols.
//!
//! A port calls a callee as `recomp::call(imports::func_X, &mut mem, ctx)`.
//! Whatever links `game` defines these: the oracle in the tests (the
//! recompiled C if it is compiled in, else a stub that runs a test double or
//! traps), and later the game build (the recompiled C, or a Rust port
//! exported under the same name).

use crate::recomp::recomp_imports;

recomp_imports! {
    func_80000450, // the entry point's second half
    func_80000520,
    func_8000052C,
    func_80000538,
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
    func_800035BC,
    func_800038E8,
    func_80003B44,
    func_80003BF8,
    func_80003E4C,
    func_80004000,
    func_80004160,
    func_80004670,
    func_80004704,
    func_800049FC,
    func_80004DFC,
    func_80004FB0,
    func_80005134,
    func_80005240,
    func_8000550C, // matrix stack reset
    func_8000556C,
    func_800059A8, // matrix stack top
    func_80005AFC,
    func_80005B1C, // a setting by its number
    func_80005B44,
    func_80005B80, // object table clear
    func_80005BB8, // object start
    func_80005CAC, // key fraction
    func_80005CD4, // float track value
    func_80005DA8, // vec3 track value
    func_80005F54, // rotation track value (slerp)
    func_80006120,
    func_80006200,
    func_8000630C,
    func_8000646C,
    func_8000651C,
    func_80006704, // key segment
    func_80006790,
    func_80006848,
    func_80006C00,
    func_80006D5C, // animation object by id and kind
    func_80006DE8, // object range
    func_80006E50, // object flags |=
    func_80006E60, // object flags &= !
    func_80006E74, // track time
    func_80006EB4, // [o + 0x110] = x
    func_80006EC0, // track time blend
    func_80006F28, // object +0xDC
    func_80006F60,
    func_80006FD4, // empty
    func_80006FDC,
    func_80006FE4,
    func_80007034,
    func_80007218,
    func_800073A4,
    func_80007488,
    func_80007728,
    func_8000787C, // volume word from a float
    func_80007A44, // slot +0x18 clear
    func_80007A80,
    func_80007B10,
    func_80007CE4, // handle lookup
    func_80007D44,
    func_80007E80,
    func_80007F5C, // handle length
    func_80007FC8,
    func_8000803C,
    func_80008090,
    func_80008530,
    func_80008540,
    func_80008548,
    func_80008610,
    func_800086F8,
    func_80008718, // special sound id
    func_80008750, // store byte 0x8009A324
    func_80008760, // sound request
    func_80008B14, // sound request if audible
    func_80008B68, // sound request at least 1.0
    func_80008BC4, // a sound at a point with its own range
    func_80008C58, // sound at a point
    func_80008F28,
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
    func_80009580,
    func_80009704,
    func_80009744, // mode parameters
    func_80009820,
    func_80009B8C,
    func_80009C0C, // the sounds along a track
    func_80009F6C,
    func_80009FA0, // draw a sprite record
    func_8000A330, // the listed sprites of a class drawn
    func_8000A44C, // record init
    func_8000A4D8,
    func_8000A53C,
    func_8000A920, // record or global on/off
    func_8000AA04, // record +0/+2 halfwords
    func_8000AA78, // record +4/+6 halfwords
    func_8000AAC0, // record +8/+0xC floats
    func_8000AAF8, // record +0x10 float
    func_8000AB24, // record or global colour bytes
    func_8000ABD4, // record texture pixels
    func_8000AC34, // record flags |=
    func_8000AC60, // record flags &= !
    func_8000AC90,
    func_8000ACC0, // entries reset
    func_8000AED4, // entry flags |=
    func_8000AEFC, // entry +6/+4/+8
    func_8000AF4C, // entry floats
    func_8000B02C, // entry +0xC/+0x10
    func_8000B0E0,
    func_8000B1B0, // entry select
    func_8000B254, // a node's transform as a matrix
    func_8000B318,
    func_8000B98C, // nearer selected entry's matrix
    func_8000BB78,
    func_8000BC10,
    func_8000C530,
    func_8000C540,
    func_8000C5F0, // push current id
    func_8000C658,
    func_8000C6C8, // float clamp-add
    func_8000C724, // int clamp-add
    func_8000C77C,
    func_8000CC1C, // edit tuning value
    func_8000D130,
    func_8000D4E8,
    func_8000D5EC, // edit setting
    func_8000D7DC, // push id 1
    func_8000D818, // pause or sound mode switch (guess)
    func_8000D89C,
    func_8000D90C,
    func_8000D960,
    func_8000D9A8,
    func_8000DA6C, // [0x8009B7E4]
    func_8000DA78,
    func_8000E680, // record position from pixels
    func_8000E738, // record +4/+6 from pixels
    func_8000E7F0,
    func_8000E8C4, // node tree first word (self)
    func_8000E9BC, // six optional bytes
    func_8000EA4C, // node tree bytes (self)
    func_8000EBE8, // project a point
    func_8000EEE0, // HUD record scaled and faded
    func_8000F0DC, // HUD marker fading by counter and centre distance, eight satellites
    func_8000F5A0, // depth probes
    func_8000FA2C,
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
    func_80010080,
    func_800105DC,
    func_80010B34,
    func_80010EA0,
    func_800116E8, // listed records off
    func_80011764,
    func_80011778,
    func_800117A4,
    func_800117E4,
    func_800117F0,
    func_80011814,
    func_80011824,
    func_80011838, // what is drawn reset
    func_80011888,
    func_800118F8,
    func_80011918,
    func_80011928,
    func_80011940, // comp_decompress
    func_80011B18, // called by game::os, game::boot
    func_80011BDC, // called by game::os, game::boot
    func_80011CDC, // rom_read
    func_80011D60, // rom_read_small
    func_80011DF0,
    func_80011E54, // select pointer k
    func_80011EA4, // select font k
    func_80011ECC, // text position
    func_80011EE8, // text position, read
    func_80011F04, // colour
    func_80011F38, // glyph rectangle
    func_800125E4, // texture load
    func_800129B8,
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
    func_8001514C,
    func_80015170,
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
    func_80017DDC,
    func_80017DE4,
    func_80017DEC,
    func_80017DF4,
    func_80017E20, // node six floats
    func_80017E54, // [o+0x14]
    func_80017E5C, // [o+0x18][k]
    func_80017E70, // node +8 setter
    func_80017E88,
    func_80017EDC,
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
    func_800183B0,
    func_800183C0,
    func_80018440,
    func_80018448,
    func_80018450, // empty (two arguments)
    func_80018470,
    func_80018480,
    func_80019B80,
    func_80019BB4,
    func_8001A408,
    func_8001ADD4,
    func_8001C404,
    func_8001CCC4,
    func_8001D05C,
    func_8001DD48,
    func_8001DDA8,
    func_8001E6C0,
    func_8001F464, // bit 1 of [0x80113688]
    func_8001F48C,
    func_8001F5AC,
    func_80020030,
    func_80021294,
    func_80021F84,
    func_80022798,
    func_800228C0,
    func_80024070,
    func_80024704,
    func_80024874,
    func_80024954,
    func_80025148,
    func_80026644,
    func_80026B3C,
    func_80027150,
    func_80027A0C,
    func_80027D24,
    func_80028070,
    func_800280D8,
    func_800281F0,
    func_80028320,
    func_80028498,
    func_80028D60, // a camera turned to its target
    func_80028E78,
    func_800290A4,
    func_80029298,
    func_8002932C,
    func_80029494, // the boxes of an object's models
    func_8002963C,
    func_80029A3C, // profile record reset
    func_80029C24, // part prices and affordability
    func_80029D38,
    func_8002A7D4,
    func_8002AD70,
    func_8002AFFC, // the menu's camera pointed at a place
    func_8002B3C8, // the menu's camera aimed at a target
    func_8002B574,
    func_8002BBA4,
    func_8002C780,
    func_8002CC28,
    func_8002D048,
    func_8002D4C4, // menu sound by id
    func_8002D598,
    func_8002D6EC,
    func_8002D968, // three bytes equal (bit 14)
    func_8002D9D0, // 4 or 3
    func_8002DA0C,
    func_8002DAD0, // unlock bit
    func_8002DB20,
    func_8002DBD8,
    func_8002DC7C,
    func_8002DCF4,
    func_8002DD7C,
    func_8002DFB0,
    func_8002DFBC,
    func_8002E028,
    func_8002E034,
    func_8002E0A8,
    func_8002E0B4,
    func_8002E124,
    func_8002E2FC,
    func_8002E4B4,
    func_8002E548,
    func_8002E5D4,
    func_8002E644,
    func_8002E6E0,
    func_8002E770,
    func_8002E82C,
    func_8002E8D4,
    func_8002E8E8,
    func_8002EA28, // pads update
    func_8002ECA0,
    func_8002F024,
    func_8002F054, // [0x800A26F4]
    func_8002F060, // f0 = [0x800D7740]
    func_8002F06C,
    func_8002F0EC,
    func_8002F144, // pause sound
    func_8002F1CC,
    func_8002F1E4,
    func_8002F1EC,
    func_8002F2D0,
    func_8002F4D0,
    func_8002FA00,
    func_8002FAC4, // heap_set_cursor
    func_8002FAFC, // heap_cursor
    func_8002FB18,
    func_8002FB90,
    func_8002FC58, // heap_free
    func_8002FC80, // heap_check
    func_8002FCD8,
    func_8002FDBC,
    func_8002FDF8,
    func_8002FEE4,
    func_8002FF38, // sprite_load
    func_80030154,
    func_80030174,
    func_80030274,
    func_80030298,
    func_80030304,
    func_80030328, // texture_read
    func_8003043C,
    func_800304AC, // texture_get
    func_80030574,
    func_800305E8,
    func_80030964, // start a block's animations
    func_80030A7C,
    func_80030B68,
    func_80030B90,
    func_80030C08,
    func_80030C98,
    func_80030EA0,
    func_80030FA0,
    func_80030FF8,
    func_80031134,
    func_80031324,
    func_800313D8,
    func_8003140C,
    func_800314DC, // channel set
    func_80031560, // channel start (self-call for all four)
    func_800315D8, // channel +0xC = 0 (self-call)
    func_80031640, // channel +8 = 0 (self-call)
    func_800316A8,
    func_80031924, // stop channel
    func_80031944,
    func_800319CC,
    func_800319F4, // start channel entry
    func_80031AB0,
    func_80031B70,
    func_80031BBC, // stop channel
    func_80031BEC,
    func_80031C04,
    func_80031F94,
    func_80031FA4,
    func_800320E0, // stats normalised
    func_800321F0, // stat update
    func_80032F2C, // stats from parts
    func_80033010,
    func_80033140,
    func_80033328,
    func_800334F4, // ease toward a clamped ratio
    func_80033590, // a point on a node pair
    func_8003365C,
    func_80033780, // a part turned and scaled in place
    func_80033878, // place a node pair
    func_80033928,
    func_8003398C,
    func_80033B94, // object +0x114 or 0
    func_80033BCC,
    func_80033C70,
    func_80033D30,
    func_80033DC4,
    func_80033DD0, // ring of 256 x 32 bytes
    func_80033E08, // Mtx ring next
    func_80033E40, // keep the view (guess)
    func_80033EEC,
    func_80033F94,
    func_8003423C,
    func_80034374, // 3x4 stack top as 4x4
    func_800344C8,
    func_800344F4, // 4x4 float to Mtx
    func_80034650, // 4x3 float to Mtx
    func_8003483C,
    func_80034948, // matrices to the RSP
    func_800349C4, // model-view matrix
    func_80034DA8, // DL projection + force matrix, clear flag
    func_80034E20, // model matrix and forced product
    func_8003527C, // DL projection + force matrix from cam
    func_800352E4, // DL projection + force matrix
    func_80035354,
    func_80035598,
    func_80035698,
    func_800356BC,
    func_800358A0, // settings-adjusted geometry mode
    func_8003594C, // material render flags
    func_80035BF0, // render state commands
    func_8003609C, // render mode switches
    func_80036314, // material texture commands
    func_800366DC, // reflection LookAt
    func_80036A1C, // box culling against the clip matrix at 0x80112E60
    func_80036F7C,
    func_80036F98, // a model's parts into a display list
    func_800374C4,
    func_80037BF8,
    func_80037C8C,
    func_80037E9C,
    func_80038294,
    func_80038388,
    func_800387F8,
    func_80038950,
    func_80038C3C, // render state reset
    func_80038D5C, // append the projection matrix
    func_80038DBC, // settings bit 6
    func_80038DF8, // six halfwords
    func_80038E58, // default Lights1
    func_80038ED0, // light slot
    func_80038F68, // light slot from default
    func_80038FE8, // light slot second light
    func_800390A4,
    func_800390AC,
    func_800390C0, // crc32_table_init
    func_80039178, // crc32
    func_800391F4,
    func_800392A4,
    func_800392E8,
    func_8003931C,
    func_80039340,
    func_800393DC,
    func_80039478,
    func_8003960C,
    func_8003964C,
    func_800396E0,
    func_80039768,
    func_80039828,
    func_80039890,
    func_800398B8,
    func_80039914,
    func_80039984,
    func_800399F0,
    func_80039A30,
    func_80039B70,
    func_80039CD8, // save or restore three words
    func_80039D34,
    func_80039EC0,
    func_8003A440,
    func_8003A4A0, // a spline point's position
    func_8003A50C,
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
    func_8003E1EC,
    func_8003E2B0, // message line (guess)
    func_8003E54C,
    func_8003E59C, // draw the listed marks
    func_8003E870, // draw the first queued string list
    func_8003E920, // draw the second queued string list
    func_8003E9D0,
    func_8003EA24,
    func_8003EA84,
    func_8003EC40,
    func_8003ECB0,
    func_8003ED74,
    func_8003EDD4,
    func_8003EFDC,
    func_8003F084,
    func_8003F1C0,
    func_8003F300, // pool elements init
    func_8003F388,
    func_8003F474,
    func_8003F560,
    func_8003F64C,
    func_8003F714, // pool element by tag
    func_8003F7B8, // pool count by id
    func_8003F800, // pool iteration begin
    func_8003F8FC, // debug hook message
    func_8003F974,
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
    func_80043598,
    func_800438BC,
    func_800441E0,
    func_800442E4,
    func_80044370,
    func_80044668,
    func_80044A7C,
    func_80044CD8,
    func_80045004,
    func_800454A8,
    func_80045588,
    func_80045634,
    func_80045694,
    func_80045C88,
    func_80045DA0,
    func_80045E80,
    func_80045F60,
    func_8004611C,
    func_80046330,
    func_800464E8,
    func_80046670,
    func_80046764,
    func_800467F8,
    func_80046870,
    func_80046974,
    func_800469B4,
    func_80046DC4,
    func_80047920,
    func_800479A4,
    func_80047A78,
    func_80047DB0,
    func_8004850C,
    func_80048A50,
    func_80048F74, // a group's objects ordered for drawing
    func_800494D0,
    func_80049C14,
    func_8004A36C,
    func_8004A5B4,
    func_8004A6A4,
    func_8004A780,
    func_8004A7F8,
    func_8004AFD4,
    func_8004B084,
    func_8004B18C,
    func_8004B3FC,
    func_8004B568,
    func_8004B6E8,
    func_8004B868,
    func_8004BAC8,
    func_8004BDFC,
    func_8004BE90,
    func_8004CA50,
    func_8004DFEC,
    func_8004E034, // cosine ease
    func_8004E0A0,
    func_8004E488, // mask bits set/clear
    func_8004E4F4,
    func_8004EA08,
    func_8004F254,
    func_8004F358,
    func_8004F6E8,
    func_8004F790,
    func_8004FE30, // choose slot
    func_8004FF7C,
    func_8004FFA8,
    func_80050208,
    func_80050290,
    func_800503E8,
    func_80050450,
    func_8005058C, // camera transition start
    func_8005065C,
    func_800509E8,
    func_80050C00,
    func_80050F88,
    func_800511B0,
    func_800513E0,
    func_8005163C,
    func_800517D8,
    func_80051898,
    func_80051934, // random sign
    func_80051994, // swap two player table words
    func_800519C0, // racer stats with a part changed
    func_80051C80,
    func_80051D2C,
    func_80051FF4, // first zero of four words
    func_80052060,
    func_800520C8, // the player with a record
    func_80052134, // progress figure
    func_800521C0, // progress figure
    func_80052208,
    func_80052A08,
    func_80052E44,
    func_800530CC,
    func_80053220, // menu buttons pressed
    func_80053300,
    func_80053AD4,
    func_80053C08,
    func_800547EC,
    func_80055AEC,
    func_80055D38,
    func_80056464,
    func_80056844,
    func_800573E8,
    func_80057ED4,
    func_80057F48,
    func_80058058,
    func_80059E54,
    func_8005B2D0,
    func_8005B3F0,
    func_8005B708,
    func_8005B764,
    func_8005B810,
    func_8005C210,
    func_8005C36C,
    func_8005D10C,
    func_8005D310,
    func_8005D324,
    func_8005DBAC,
    func_8005E1A4,
    func_8005EA0C,
    func_8005EA70,
    func_8005EAC0,
    func_8005EC18,
    func_8005ED70,
    func_8005EE18,
    func_8005EEFC, // root
    func_8005EF08,
    func_8005F31C,
    func_8005F33C,
    func_8005F4D8,
    func_8005F948,
    func_8005F9CC,
    func_8005FA38,
    func_80060030,
    func_800600A0,
    func_80060668,
    func_80060880,
    func_80060C6C, // show or hide a node by flag bit 2
    func_80060D70,
    func_80060DE4,
    func_80062EC8,
    func_80063084,
    func_80063344,
    func_800636D0,
    func_8006373C,
    func_80063AA0,
    func_80063AE0,
    func_80063B60,
    func_80063D0C,
    func_80063E08,
    func_80063E4C,
    func_80063EF4,
    func_80064034,
    func_80064A48, // a child node's position
    func_80064A88, // the row's way there stepped
    func_80064AF4,
    func_80064B44,
    func_80064E90, // hide and free
    func_80065804,
    func_80065810, // start a Smok element
    func_80065C50, // set position
    func_80065C74, // set vector
    func_80065C98, // set +0x68
    func_80065CB0, // set +0xF0
    func_80065CD0, // two angles
    func_80065E18,
    func_80065E54, // pitch and roll toward the ground (guess)
    func_80066144,
    func_800665A4,
    func_80066A80,
    func_800670CC,
    func_800672D4,
    func_80067718, // engine flame (guess)
    func_800678A8,
    func_80067AB4,
    func_80067C70,
    func_80068410,
    func_800689A0,
    func_80068AAC,
    func_80068D04,
    func_8006907C,
    func_800695D4,
    func_80069A64,
    func_80069EC0,
    func_8006A3EC,
    func_8006A49C,
    func_8006A9D4,
    func_8006ABD0,
    func_8006AF48,
    func_8006B304,
    func_8006B9C8,
    func_8006BB50,
    func_8006BC74,
    func_8006C6D0,
    func_8006C708,
    func_8006C828,
    func_8006C950,
    func_8006CA2C,
    func_8006D0C0, // whether a way is too far
    func_8006D150,
    func_8006D7F0,
    func_8006D9DC,
    func_8006DB1C, // engine pitch with a gear (guess)
    func_8006E034,
    func_8006E1CC,
    func_8006E2FC,
    func_8006E42C,
    func_8006E6F8,
    func_8006FA08,
    func_8006FB00,
    func_8006FC80,
    func_8006FDE4,
    func_8006FED0,
    func_800703A0,
    func_800704A8,
    func_80070764,
    func_80070BBC,
    func_80070E98,
    func_8007134C,
    func_80071820, // charge a meter
    func_80072AD0,
    func_80073470,
    func_800735BC, // run object list
    func_80073640, // stop object list
    func_800736AC, // any object of a list stopped or finished
    func_80073708,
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
    func_8007C64C,
    func_8007C818,
    func_8007CC48,
    func_8007CD50,
    func_8007D310, // transform node listed
    func_8007D3CC, // set up the track's triggers by kind (guess)
    func_8007DA20,
    func_8007DBA4, // grid cell mask of a box
    func_8007DED8, // set up a node tree's triggers and grid masks (guess)
    func_8007E0AC,
    func_8007E0EC,
    func_8007E988,
    func_8007EB7C,
    func_8007EE40, // getter [0x800A6700]
    func_8007EE4C, // a walker made on a spline
    func_8007EE98, // a walker set to a segment
    func_8007F22C, // a cleared output
    func_8007F23C, // a cleared output
    func_8007F24C, // a walker moved to a point
    func_8007F560,
    func_8007F914,
    func_8007FD98,
    func_8007FDC0,
    func_80080148,
    func_800801B8,
    func_80080350, // zero
    func_8008035C, // spline walker value
    func_80080408, // the track's part at a walker
    func_80080498, // a pod's walker moved to the pod
    func_800807E0,
    func_800808E0,
    func_80080A1C,
    func_80080BEC,
    func_80080D08, // the kept frame of the spline's end
    func_80080DB4,
    func_800811C0,
    func_800811CC,
    func_800811DC, // 64-bit tick count
    func_80081260,
    func_8008126C,
    func_800812E8,
    func_80081360,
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
    func_800834DC,
    func_800834F0, // tube geometry under a node tree (self-recursive)
    func_80083D80, // first box in world space (self)
    func_80083EFC, // the nearest point of a triangle
    func_80084148,
    func_80084324,
    func_800844C8,
    func_800845A0,
    func_80084A3C,
    func_80084BDC,
    func_80084C30,
    func_80084CC4,
    func_80084D44,
    func_80084EB8,
    func_8008528C,
    func_80085AB4,
    func_80085D44,
    func_80085E20,
    func_80085EB0,
    func_80085F78, // camera record +0x154
    func_80085FB0, // perspective matrix (guess)
    func_80086178, // viewport from a rectangle
    func_800862D8, // camera rectangle, viewport, perspective (guess)
    func_8008635C, // camera mode (guess)
    func_800863C8, // a camera's defaults
    func_800865E8,
    func_80086730, // set a camera record's parameters
    func_8008681C, // rigid inverse
    func_80086930, // a camera's matrices
    func_80086A20, // light from floats
    func_80086B8C, // a light's second light from floats
    func_80086CA0,
    func_80086CC8, // three halfwords at 0x801488B8
    func_80086CE0,
    func_80086EB4, // a camera's commands
    func_80087080,
    func_800870D0,
    func_80087198,
    func_80087754,
    func_800877AC,
    func_80087814, // queue a screen rectangle
    func_800879B8,
    func_80087CC0,
    func_80087D70,
    func_80087E80, // osRecvMesg (difftest::mq double)
    func_80087FC0, // alHeapDBAlloc
    func_80088020, // alUnlink
    func_80088050, // alLink
    func_800880AC,
    func_800880E0, // osCreateMesgQueue
    func_80088110,
    func_80088150,
    func_800882B0,
    func_80088360,
    func_800883E0, // osAiGetLength (a double)
    func_800883F8,
    func_80088450,
    func_80088488,
    func_800884E8,
    func_80088500,
    func_80088538,
    func_800887D0,
    func_80088AD0,
    func_80088B00,
    func_80088B20,
    func_80088B70,
    func_80089144,
    func_80089290, // bank patching
    func_80089384,
    func_800894D0, // sound player record allocate
    func_80089570,
    func_80089590,
    func_800895E0,
    func_80089610,
    func_80089670,
    func_800896D0,
    func_80089730,
    func_80089790,
    func_80089800,
    func_80089870,
    func_800899E0,
    func_80089AB0,
    func_80089BB0,
    func_80089C34,
    func_80089CC0,
    func_8008A2F0,
    func_8008A360, // osViSwapBuffer
    func_8008A3B0,
    func_8008A5F8,
    func_8008A6B4,
    func_8008A710,
    func_8008A750, // cosf
    func_8008A8C0, // sinf
    func_8008AB0C,
    func_8008AB48, // __ull_div
    func_8008AB84, // __ll_lshift
    func_8008ABEC, // __ll_div
    func_8008AC48, // __ll_mul
    func_8008ADA0,
    func_8008ADB0,
    func_8008AE30, // osSetEventMesg
    func_8008AEA0,
    func_8008AFBC,
    func_8008B14C,
    func_8008B190,
    func_8008B1B0,
    func_8008B318,
    func_8008B424,
    func_8008B580,
    func_8008B810,
    func_8008B960,
    func_8008BAB0,
    func_8008BDC0,
    func_8008BF3C,
    func_8008BFB0,
    func_8008C090,
    func_8008C100,
    func_8008C190,
    func_8008C280,
    func_8008C2F0,
    func_8008C31C,
    func_8008C344,
    func_8008C390,
    func_8008C550, // osGetCount (no C: a double in tests)
    func_8008C738,
    func_8008C770,
    func_8008C7B0, // osJamMesg (difftest::mq double)
    func_8008C900,
    func_8008C930, // osSendMesg (difftest::mq double)
    func_8008CA80, // __osDisableInt
    func_8008CAA0, // __osRestoreInt
    func_8008CAC0,
    func_8008D12C,
    func_8008D22C,
    func_8008D274,
    func_8008D284,
    func_8008D410,
    func_8008D420, // called by game::os, game::boot
    func_8008D450,
    func_8008D510,
    func_8008D554,
    func_8008D5A8,
    func_8008D5FC,
    func_8008D684,
    func_8008D72C,
    func_8008D7D0,
    func_8008D870,
    func_8008DCB0,
    func_8008DD50,
    func_8008DEA0,
    func_8008E420,
    func_8008E9F0,
    func_8008ED18,
    func_8008EE04,
    func_8008EEE4,
    func_8008F0B4,
    func_8008F34C,
    func_8008F950,
    func_8008FA60,
    func_8008FC3C,
    func_8008FD60,
    func_8008FDEC,
    func_8008FE60,
    func_8008FEB0,
    func_8008FF98,
    func_800900E0,
    func_80090170,
    func_80090200,
    func_800902A0,
    func_80090330,
    func_800903D0,
    func_80090450,
    func_80090500, // osSetIntMask (a double)
    func_800905A0,
    func_800905F0,
    func_80090634,
    func_80090660,
    func_800906F0,
    func_800907D0,
    func_80090880,
    func_8009094C,
    func_80090A0C,
    func_80090AB0,
    func_80090B24,
    func_80090C20,
    func_80090F70,
    func_800910D4,
    func_80091280,
    func_80091354,
    func_80091630,
    func_80091B68,
    func_80091E34,
    func_80091FD0,
    func_80092050,
    func_80092250,
    func_80092560,
    func_800926A0,
    func_80092850,
    func_800928F0,
    func_80092B10,
    func_80093180,
    func_800937D0,
    func_80093820,
    func_80093864,
    func_80093890,
    func_800938F0,
    func_80093900,
    func_80093980,
    func_80093990,
    func_800939D0,
    func_80093A60,
    func_80093A90,
    func_80093B60,
    func_80093C00, // called by game::os, game::boot
    func_80093C10, // called by game::os, game::boot
    func_80093C20, // called by game::os, game::boot
    func_80093C30, // called by game::os, game::boot
    func_80093C80, // called by game::os, game::boot
    func_80093CD0, // called by game::os, game::boot
    func_80093D50, // called by game::os, game::boot
    func_80093DB0,
    func_80093E3C,
    func_80093FB4,
    func_80094028,
    func_800941B0,
    func_800941D0,
    func_800941E0,
    func_80094C80,
    func_80094E44,
    func_80094ED0,
    func_80095048,
    func_800950F4,
    func_80095990,
    func_80095AA0, // alFilterNew
    func_80095AC0,
    func_80095B68,
    func_80095C20,
    func_80095DA8,
    func_80095F34,
    func_800963B4,
    func_80096710, // alCopy
    func_80096930,
    func_80096A00,
    func_80096AD0,
    func_80096BF0,
    func_80096E90,
    func_80097400,
    func_80097950,
    func_80097980,
    func_80097990,
    func_800979F0,
    func_80097B80,
    func_80097D20,
    func_80097D70,
    func_80097E60,
    func_80097F60,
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

        /// `lw` of a device's register (`0xA4000000` on: SP, DP, MI, VI, AI, PI, RI, SI, the
        /// cartridge, the PIF). The tests give injected words, the runtime its devices'.
        pub fn io_read(vaddr: u32) -> u32;

        /// `sw` to a device's register. The device may read or write RDRAM at once.
        pub fn io_write(rdram: *mut u8, vaddr: u32, value: u32);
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

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn io_read(_vaddr: u32) -> u32 {
        eprintln!("io_read is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }

    #[cfg(test)]
    #[no_mangle]
    pub unsafe extern "C" fn io_write(_rdram: *mut u8, _vaddr: u32, _value: u32) {
        eprintln!("io_write is only linked in the oracle or the game build, not game's unit tests");
        std::process::abort();
    }
}
