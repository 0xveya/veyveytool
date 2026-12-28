function Test_Activate(ai, goal)
    local v1 = ai:GetDist(TARGET_ENE_0)
    local v2 = ai:GetRandam_Int(1, 100)
    if v1 >= 5 and v2 <= 30 then
        far(v1)
    elseif v1 < 2 or ai:IsFinished() then
        near(v2)
    elseif not ready(ai) then
        if v2 == 1 then
            one()
        end
    else
        other(v1, v2)
    end
    if a and b then
    else
        neither()
    end
    if a or b and (c or d) then
        return true
    end
    return v1 + v2
end

function Test_Update(ai, goal)
    if (a or b) and c ~= 3 then
        both()
    end
    if not a and not b then
        none()
    end
    if a then
        first()
        if b then
            second()
        else
            third()
        end
    end
    if a then
        return 1
    else
        return 2
    end
end

function loops(arg0)
    for v1 = 1, 10 do
        if v1 == arg0 then
            break
        end
        print(v1)
    end
    for v2 = 10, 1, -1 do
        print(v2)
    end
    for v3, v4 in pairs(arg0) do
        print(v3, v4)
    end
    while more(arg0) do
        next(arg0)
    end
    repeat
        local v5 = step(arg0)
    until count > 3 or arg0.done
end

function empty(arg0)
    if arg0.low and (arg0.near or arg0.ready) then
    elseif arg0.high and (arg0.far or arg0.ready) then
    else
        print(arg0)
    end
    local v1 = random(0, 1)
    if v1 == 1 then
        v1 = 702
    else
        v1 = 703
    end
    print(arg0)
end
