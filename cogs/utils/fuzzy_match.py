from difflib import SequenceMatcher
from typing import List, Optional, Tuple


def get_similarity(a: str, b: str) -> float:
    return SequenceMatcher(None, a.lower(), b.lower()).ratio()


def find_similar_commands(input_cmd: str, valid_commands: List[str], threshold: float = 0.6, max_suggestions: int = 3) -> List[str]:
    if not input_cmd or not valid_commands:
        return []
    
    similarities = []
    for cmd in valid_commands:
        ratio = get_similarity(input_cmd, cmd)
        if ratio >= threshold:
            similarities.append((cmd, ratio))
    
    similarities.sort(key=lambda x: x[1], reverse=True)
    return [cmd for cmd, _ in similarities[:max_suggestions]]


def get_suggestion_message(input_cmd: str, suggestions: List[str]) -> str:
    if not suggestions:
        return f"command '!{input_cmd}' not found. type !help to see all commands."
    
    if len(suggestions) == 1:
        return f"command '!{input_cmd}' not found. did you mean **!{suggestions[0]}**?"
    
    suggestion_list = ", ".join([f"**!{cmd}**" for cmd in suggestions])
    return f"command '!{input_cmd}' not found. did you mean: {suggestion_list}?"


def check_typos(word: str, valid_words: List[str]) -> Optional[str]:
    word = word.lower()
    
    for valid in valid_words:
        valid_lower = valid.lower()
        
        if len(word) == len(valid_lower):
            diff_count = sum(1 for a, b in zip(word, valid_lower) if a != b)
            if diff_count == 1:
                return valid
        
        if len(word) == len(valid_lower) - 1:
            for i in range(len(valid_lower)):
                if valid_lower[:i] + valid_lower[i+1:] == word:
                    return valid
        
        if len(word) == len(valid_lower) + 1:
            for i in range(len(word)):
                if word[:i] + word[i+1:] == valid_lower:
                    return valid
    
    return None


def find_best_match(input_cmd: str, valid_commands: List[str]) -> Tuple[Optional[str], List[str]]:
    typo_match = check_typos(input_cmd, valid_commands)
    
    fuzzy_matches = find_similar_commands(input_cmd, valid_commands, threshold=0.55, max_suggestions=3)
    
    if typo_match and typo_match not in fuzzy_matches:
        fuzzy_matches = [typo_match] + fuzzy_matches[:2]
    
    return (typo_match, fuzzy_matches)
