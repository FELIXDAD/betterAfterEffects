use super::*;
use bae_model::ParamKind;
use settings::{CryptoSelection, IdChannel, Route, Routing};

pub(super) fn entries() -> [Builtin; 4] {
    let mut matte = entry(
        DefBuilder::new("ADBE ID MATTE", "ID Matte", "3D Channel")
            .popup(
                1,
                "Aux. Channel",
                "辅助通道",
                2,
                &["Material ID", "Object ID"],
            )
            .static_param()
            .int(2, "ID Selection", "ID 选择", 0, [0, 32000])
            .slider(
                3,
                "Feather",
                "羽化",
                0.,
                [0., 32000.],
                [0., 100.],
                1,
                "pixels",
            )
            .checkbox(4, "Invert", "反转", false)
            .checkbox(5, "Use Coverage", "使用范围", false),
        Method::IdMatte,
        "id-matte",
        "ID 遮罩",
    );
    matte
        .info
        .param_options_zh
        .push((1, vec!["材质 ID".into(), "对象 ID".into()]));
    let custom =
        |b: &mut DefBuilder, id, name| b.push(id, name, name, ParamKind::ArbitraryData, None);
    let mut crypto = DefBuilder::new("Cryptomatte", "Cryptomatte", "3D Channel");
    custom(&mut crypto, 1, "Settings");
    let crypto = entry(
        crypto
            .popup(
                2,
                "Output",
                "Output",
                1,
                &["Colors", "Matted Colors", "Matted RGBA", "Matte Only"],
            )
            .checkbox(3, "Selection Mode", "Selection Mode", false),
        Method::Crypto,
        "cryptomatte",
        "Cryptomatte",
    );
    let mut extract = DefBuilder::new("EXtractoR", "EXtractoR", "3D Channel");
    custom(&mut extract, 13, "Channel Info");
    extract.push(11, "Process", "Process", ParamKind::GroupStart, None);
    let range = [-3.40282346638529e38, 3.40282346638529e38];
    extract = extract
        .slider(
            5,
            "Black Point",
            "Black Point",
            0.,
            range,
            [0., 1.],
            3,
            "none",
        )
        .slider(
            6,
            "White Point",
            "White Point",
            1.,
            range,
            [0., 1.],
            3,
            "none",
        )
        .checkbox(7, "UnMult", "UnMult", false);
    extract.push(12, "", "", ParamKind::GroupEnd, None);
    let extract = entry(extract, Method::Routing, "extractor", "EXtractoR");
    let mut id = DefBuilder::new("IDentifier", "IDentifier", "3D Channel");
    custom(&mut id, 5, "Channel Info");
    let id = entry(
        id.popup(
            3,
            "Display",
            "Display",
            1,
            &["Colors", "Luma Matte", "Alpha Matte", "Raw"],
        )
        .int(4, "ID", "ID", 0, [0, 2147483647]),
        Method::Identifier,
        "identifier",
        "IDentifier",
    );
    [matte, crypto, extract, id]
}

pub(super) fn uniforms(
    method: Method,
    channels: &FootageChannels,
    params: Params<'_>,
    u: &mut gpu::UniformWriter,
) -> Option<(Arc<bae_gpu::channels::ChannelPlanes>, Vec<u32>)> {
    let mut ids = depth::planes(channels, method, params);
    let mut ranks = &[][..];
    let mut objects = Vec::new();
    match method {
        Method::IdMatte => {
            ids[0] = plane(
                channels,
                if params.popup(1) == 1 {
                    depth::MATERIAL
                } else {
                    depth::OBJECT
                },
            );
            ids[1] = plane(channels, &["Coverage", "Cov"]);
            u.u32(256, params.f(2) as u32);
        }
        Method::Identifier => {
            let choice: IdChannel = settings::read(params.value(5));
            ids[0] = if choice.name.is_empty() {
                plane(channels, depth::OBJECT)
            } else {
                plane(channels, &[&choice.name])
            };
            u.u32(256, params.f(4) as u32);
        }
        Method::Routing => {
            let routing: Routing = settings::read(params.value(13));
            ids = std::array::from_fn(|lane| match &routing.channels[lane] {
                Route::Copy => -1,
                Route::Channel(name) => channels
                    .info
                    .channels
                    .iter()
                    .position(|c| c.name == *name)
                    .map_or(if lane == 3 { -2 } else { -3 }, |index| index as i32),
            });
        }
        Method::Crypto => {
            let sel: CryptoSelection = settings::read(params.value(1));
            let groups = &channels.info.crypto;
            let layer = if sel.layer.is_empty() {
                groups.first()
            } else {
                groups.iter().find(|l| l.name == sel.layer)
            };
            if let Some(layer) = layer {
                ranks = &layer.ranks;
                objects.extend(sel.objects);
                u.u32(256, objects.len() as u32)
                    .u32(260, ranks.len() as u32);
            }
            ids = [-1; 4];
        }
        _ => {}
    }
    let requested: Vec<_> = ids
        .iter()
        .chain(ranks.iter().flatten())
        .filter_map(|i| usize::try_from(*i).ok())
        .collect();
    let planes = channels.planes(&requested)?;
    let mapped = |i: i32| {
        if i >= 0 {
            planes.indices[&(i as usize)]
        } else {
            match i {
                -2 => i32::MAX,
                -3 => i32::MAX - 1,
                _ => -1,
            }
        }
    };
    for (i, rank) in ranks.iter().enumerate() {
        u.i32s(272 + i * 16, &rank.map(mapped));
    }
    u.i32s(80, &ids.map(mapped));
    Some((planes, objects))
}
