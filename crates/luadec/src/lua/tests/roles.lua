local baseDist2 = 4

function choose(ai, goal)
    local probabilities = {}
    local acts = {}
    local paramTbls = {}
    Common_Clear_Param(probabilities, acts, paramTbls)
    local weightScale = 1
    local threshold = 50
    local random = ai:GetRandam_Int(1, 100)
    if random <= threshold then
        weightScale = 2
    end

    probabilities[1] = 10 * weightScale
    local afterAct = REGIST_FUNC(ai, goal, finish)
    Common_Battle_Activate(ai, goal, probabilities, acts, afterAct, paramTbls)
end

function move(ai, goal)
    local stopDist = baseDist2
    local runDist = baseDist2 + 5
    local guardOdds = 100
    Approach_Act(ai, goal, stopDist, runDist, guardOdds)
    check(baseDist1)
end

function other()
    return baseDist2
end

function finish(_, goal)
    local successDist = 3
    local turnTime = 1
    local frontAngle = 20
    goal:AddSubGoal(GOAL_COMMON_AttackTunableSpin, 5, 3000, TARGET_ENE_0, successDist, turnTime, frontAngle)
    local upperAngle = 30
    local lowerAngle = 40
    goal:AddSubGoal(GOAL_COMMON_ComboFinal, 5, 3001, TARGET_ENE_0, successDist, upperAngle, lowerAngle)
end
