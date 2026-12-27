// Return only interface color descriptors. No document or preference changes.
function interfaceColors() {
    var s = stringIDToTypeID;
    var target = new ActionReference();
    target.putEnumerated(s("application"), s("ordinal"), s("targetEnum"));
    var state = executeActionGet(target);
    var roles = new ActionDescriptor();
    for (var i = 0; i < state.count; i++) {
        var id = state.getKey(i);
        var key = typeIDToStringID(id);
        if (/^interface/.test(key) && state.getType(id) === DescValueType.OBJECTTYPE &&
            state.getObjectType(id) === s("interfaceColor")) {
            roles.putObject(id, s("interfaceColor"), state.getObjectValue(id));
        }
    }
    var request = new ActionDescriptor();
    request.putObject(s("object"), s("object"), roles);
    return executeAction(s("convertJSONdescriptor"), request, DialogModes.NO).getString(s("json"));
}
