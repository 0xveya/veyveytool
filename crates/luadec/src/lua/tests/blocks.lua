function Test_Activate(ai, goal)
    local distance = ai:GetDist(TARGET_ENE_0)
    local random = ai:GetRandam_Int(1, 100)
    if distance >= 5 and random <= 30 then
        far(distance)
    elseif distance < 2 or ai:IsFinished() then
        near(random)
    elseif not ready(ai) then
        if random == 1 then
            one()
        end
    else
        other(distance, random)
    end

    if a and b then
    else
        neither()
    end

    if a or b and (c or d) then
        return true
    end

    return distance + random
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
    for i = 1, 10 do
        if i == arg0 then
            break
        end
        print(i)
    end

    for i = 10, 1, -1 do
        print(i)
    end

    for key, value in pairs(arg0) do
        print(key, value)
    end

    while more(arg0) do
        next(arg0)
    end

    repeat
        local _ = step(arg0)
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

function discard(_, arg1)
    local _, _, _ = 0, 0, 0
    use(arg1)
end

function keep(arg0)
    local v1 = 1
    _(arg0)
end
