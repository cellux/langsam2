(defmulti describe (fn [x] (type x)))
(defmethod describe Int [x] (str "int:" x))
(defmethod describe String [x] (str "str:" x))
(defmethod describe :default [x] (str "other:" (type x)))

(defmulti combine (fn [a b] [(type a) (type b)]))
(defmethod combine [Int Int] [a b] (+ a b))
(defmethod combine [String String] [a b] (str a b))
(defmethod combine :default [a b] [a b])

(list (describe 7) (describe "a") (describe true)
      (combine 2 3) (combine "x" "y") (combine 1 "b")
      (multimethod? describe) (multimethod? {}))
