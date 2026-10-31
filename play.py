import os
import subprocess
import sys

from cards import rank, suit
from engine import Durak
from heuristic import heuristic_action
from search import ismcts_action

BINARY = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "rust",
    "target",
    "release",
    "durak.exe" if os.name == "nt" else "durak",
)

CARD_RANKS = ("6", "7", "8", "9", "10", "J", "Q", "K", "A")
CARD_SUITS = ("S", "C", "H", "D")


def format_card(card):
    return f"{CARD_RANKS[rank(card)]}{CARD_SUITS[suit(card)]}"


def format_action(action):
    action_type, card = action
    if action_type == "take":
        return "Take cards"
    if action_type == "end":
        return "End bout"
    return f"{action_type.capitalize()} with {format_card(card)}"


def format_table(table):
    if not table:
        return "empty"

    rows = []
    for attack, defence in table:
        defence_text = "-" if defence is None else format_card(defence)
        rows.append(f"{format_card(attack)} / {defence_text}")
    return ", ".join(rows)


def show_game(game, player):
    opponent = 1 - player
    role = "attacking" if player == game.attacker else "defending"

    print()
    print(f"Trump: {format_card(game.trump_card)}    Talon: {len(game.talon)}")
    print(f"Opponent: {len(game.hands[opponent])} cards")
    print(f"Table: {format_table(game.table)}")
    print("Your hand: " + " ".join(format_card(card) for card in game.hands[player]))
    print(f"You are {role}.")


def human_action(game):
    show_game(game, game.current_player())
    actions = game.get_actions()

    print()
    for number, action in enumerate(actions, 1):
        print(f"{number}. {format_action(action)}")

    while True:
        try:
            choice = int(input("Choose: "))
        except ValueError:
            choice = 0

        if 1 <= choice <= len(actions):
            return actions[choice - 1]
        print(f"Choose a number from 1 to {len(actions)}.")


def play(agents):
    game = Durak()
    while game.phase != "OVER":
        game.apply(agents[game.current_player()](game))
    return game.durak


def match(agent_a, agent_b, games=100):
    losses = [0, 0]
    draws = 0

    for game_number in range(games):
        swapped = game_number % 2 == 1
        agents = [agent_b, agent_a] if swapped else [agent_a, agent_b]

        durak = play(agents)
        if durak is None:
            draws += 1
        else:
            losses[1 - durak if swapped else durak] += 1

    print(
        f"A lost {losses[0] / games:.1%}, B lost {losses[1] / games:.1%}, draws {draws}"
    )


def hand_mask(cards):
    mask = 0
    for card in cards:
        mask |= 1 << card
    return mask


def table_field(table):
    if not table:
        return "-"
    return ",".join(
        f"{attack}:{'-' if defence is None else defence}" for attack, defence in table
    )


def move_line(game, millis):
    return (
        f"move {hand_mask(game.hands[0])} {hand_mask(game.hands[1])} "
        f"{hand_mask(game.discard)} {len(game.talon)} {game.trump_card} "
        f"{table_field(game.table)} {game.attacker} {game.phase} "
        f"{game.max_attacks} {millis}"
    )


def parse_action(reply):
    if reply == "t":
        return ("take", None)
    if reply == "e":
        return ("end", None)
    return ("attack" if reply[0] == "a" else "defend", int(reply[1:]))


class RustEngine:
    def __init__(self, millis=30, binary=BINARY):
        if not os.path.exists(binary):
            raise SystemExit(
                f"{binary} is missing, build it with\n"
                f"    cargo build --release --manifest-path rust/Cargo.toml"
            )

        self.millis = millis
        self.process = subprocess.Popen(
            [binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )

    def __call__(self, game):
        self.process.stdin.write(move_line(game, self.millis) + "\n")
        self.process.stdin.flush()

        reply = self.process.stdout.readline().strip()
        if not reply or reply.startswith("error"):
            raise RuntimeError(f"the engine answered {reply!r}")
        return parse_action(reply)

    def close(self):
        self.process.stdin.write("quit\n")
        self.process.stdin.flush()
        self.process.wait()


def human_game():
    human = 0
    game = Durak()

    while game.phase != "OVER":
        if game.current_player() == human:
            action = human_action(game)
        else:
            action = heuristic_action(game)
            print(f"\nComputer: {format_action(action)}")
        game.apply(action)

    print()
    if game.durak is None:
        print("Draw")
    elif game.durak == human:
        print("You are the durak")
    else:
        print("You won")


if "human" in sys.argv[1:]:
    human_game()
elif "python" in sys.argv[1:]:
    match(ismcts_action, heuristic_action, games=50)
else:
    engine = RustEngine()
    try:
        match(engine, heuristic_action, games=50)
    finally:
        engine.close()
