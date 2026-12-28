limit = 5
names = {"a", "b", key = 1, [3] = true}

function pick(arg0, arg1)
    local v1 = arg0 or 5
    local v2 = arg0 and arg1 or 0
    local result = arg0 == arg1
    local result2 = not arg0
    local result3 = 30
    if arg0 then
        result3 = result3 + 30
    end

    local result4
    if arg1 then
        result4 = 1
    end

    return v1 .. v2 .. "text", result, result2, result3, result4
end

function sums(arg0, ...)
    local v1 = {}
    v1[1] = (arg0 + 1) * 2 ^ 3
    v1.last = -(arg0 - 1) / 4
    v1.same = 5 - (3 - arg0)
    local v2, v3 = both(arg0)
    v3 = both(v2)
    arg0.list = {both(v3)}
    return both(v2, both(v3, (both(arg))))
end

function outer(arg0)
    local v1 = 0
    local function v2(arg0)
        v1 = v1 + arg0
        return v2(v1)
    end
    arg0.add = function(arg0)
        return v2(arg0)
    end
    return v1
end

function late(arg0)
    local v1 = {1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1016,
            1017, 1018, 1019, 1020, 1021, 1022, 1023, 1024, 1025, 1026, 1027, 1028, 1029, 1030, 1031, 1032, 1033, 1034,
            1035, 1036, 1037, 1038, 1039, 1040, 1041, 1042, 1043, 1044, 1045, 1046, 1047, 1048, 1049, 1050, 1051, 1052,
            1053, 1054, 1055, 1056, 1057, 1058, 1059, 1060, 1061, 1062, 1063, 1064, 1065, 1066, 1067, 1068, 1069, 1070,
            1071, 1072, 1073, 1074, 1075, 1076, 1077, 1078, 1079, 1080, 1081, 1082, 1083, 1084, 1085, 1086, 1087, 1088,
            1089, 1090, 1091, 1092, 1093, 1094, 1095, 1096, 1097, 1098, 1099, 1100, 1101, 1102, 1103, 1104, 1105, 1106,
            1107, 1108, 1109, 1110, 1111, 1112, 1113, 1114, 1115, 1116, 1117, 1118, 1119, 1120, 1121, 1122, 1123, 1124,
            1125, 1126, 1127, 1128, 1129, 1130, 1131, 1132, 1133, 1134, 1135, 1136, 1137, 1138, 1139, 1140, 1141, 1142,
            1143, 1144, 1145, 1146, 1147, 1148, 1149, 1150, 1151, 1152, 1153, 1154, 1155, 1156, 1157, 1158, 1159, 1160,
            1161, 1162, 1163, 1164, 1165, 1166, 1167, 1168, 1169, 1170, 1171, 1172, 1173, 1174, 1175, 1176, 1177, 1178,
            1179, 1180, 1181, 1182, 1183, 1184, 1185, 1186, 1187, 1188, 1189, 1190, 1191, 1192, 1193, 1194, 1195, 1196,
            1197, 1198, 1199, 1200, 1201, 1202, 1203, 1204, 1205, 1206, 1207, 1208, 1209, 1210, 1211, 1212, 1213, 1214,
            1215, 1216, 1217, 1218, 1219, 1220, 1221, 1222, 1223, 1224, 1225, 1226, 1227, 1228, 1229, 1230, 1231, 1232,
            1233, 1234, 1235, 1236, 1237, 1238, 1239, 1240, 1241, 1242, 1243, 1244, 1245, 1246, 1247, 1248, 1249, 1250,
            1251, 1252, 1253, 1254, 1255, 1256, 1257, 1258, 1259, 1260, 1261, 1262, 1263, 1264, 1265, 1266, 1267, 1268,
            1269, 1270, 1271, 1272, 1273, 1274, 1275, 1276, 1277, 1278, 1279, 1280, 1281, 1282, 1283, 1284, 1285, 1286,
            1287, 1288, 1289, 1290, 1291, 1292, 1293, 1294, 1295, 1296, 1297, 1298, 1299}
    arg0:IsReady(v1)
    arg0.other:IsReady(1.5)
    return arg0.other.last == "last"
end

function shared(ai)
    local result = {}
    local result2 = 1
    result2, other = both(ai)
    result[1], result[2] = both(result2)
    if 3 < ai:GetDist() then
        result2 = 3030
        result2 = result2 + ai
    end

    if ai:IsReady() and (result2 == 10) == true then
        return 1
    end

    call(1, {[1] = 5})
    local result3 = random(1, 2)
    if result3 == 1 then
        result3 = 702
    else
        result3 = 703
    end

    local result4 = false
    result4 = result4 or ai.a or ai.b
    if result3 == 5 then
        result2 = 1
    end

    if false then
        result2 = 2
    else
        result2 = 3
    end

    return result, result2, result3, result4
end

function chosen(arg0)
    local result
    if arg0.a then
        result = arg0.b and (not (arg0.c > 0) or not result)
    elseif arg0.d then
        result = arg0.e == 1
    else
        result = arg0.f or 5
    end

    return result
end
