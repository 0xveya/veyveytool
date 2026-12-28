function Test_Activate(ai, goal)
    local act01Odds = 10
    local act02Odds = 20
    local odds = 30
    if ai:IsFinishTimer(1) then
        act01Odds = 40
    end

    local random = ai:GetRandam_Int(1, act01Odds + act02Odds + odds)
    if random <= act01Odds then
        Test_Act01(ai, goal)
    elseif act01Odds + act02Odds >= random then
        Test_Act02(ai, goal)
    else
        rest(ai, goal)
    end
end

function upTo(ai, goal)
    local threshold = 10
    local threshold2 = 30
    local random = ai:GetRandam_Int(1, 100)
    if random <= threshold then
        Test_Act01(ai, goal)
    elseif random <= threshold2 then
        Test_Act02(ai, goal)
    end
end

function Damaged_Act(ai, goal, responseDist, responseOdds)
    local random = ai:GetRandam_Int(1, 100)
    if random <= responseOdds and ai:GetDist(TARGET_ENE_0) <= responseDist then
        goal:ClearSubGoal()
    end
end

function OnIf_1(ai, goal, codeNo)
    local animation = goal:GetParam(0)
    local lowerAngle = goal:GetParam(1)
    local successDist = 2
    local upperAngle = 30
    goal:AddSubGoal(GOAL_COMMON_ComboFinal, 5, animation, TARGET_ENE_0, successDist, upperAngle, lowerAngle)
    Parry_Act(ai, goal, codeNo)
end

function count(arg0)
    local unused = 0
    local result = 0
    for i = 1, 5 do
        for key, value in pairs(arg0) do
            result = result + value * i
            unused = key
        end
    end

    return result
end
